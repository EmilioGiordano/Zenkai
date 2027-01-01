use std::io::{Cursor, Read, Write};
use std::path::Path;
use std::sync::Arc;

use proptest::prelude::*;
use zenkai_types::{
    CellNote, CellPos, ColIdx, NoteKind, NotesDeleted, Range, RowIdx, SheetId, ShownValues,
    StyleChange, selected_notes, selects_deletable_note,
};

use crate::error::EngineError;
use crate::file::{Unsupported, open_xlsx, open_xlsx_with};
use crate::save::{SaveTarget, save_xlsx};
use crate::workbook::{Engine, Workbook};
use crate::xlsx_read::XlsxReader;

const SHEET: SheetId = SheetId(0);
const SECOND: SheetId = SheetId(1);

fn at(a1: &str) -> CellPos {
    CellPos::parse_a1(a1).unwrap()
}

fn range(a1: &str) -> Range {
    Range::parse_a1(a1).unwrap()
}

#[derive(Default)]
struct Fixture<'a> {
    second_sheet: bool,
    with_header_picture: bool,
    with_form_control: bool,
    with_foreign_shape: bool,
    with_merge: bool,
    with_array_formula: bool,
    with_text_numbers: bool,
    with_header_row: bool,
    comments: &'a str,
    vml_cells: &'a [&'a str],
    threaded: Option<&'a str>,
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

const CONTROL_SHAPE: &str = concat!(
    r##"<v:shape id="_x0000_s2001" type="#_x0000_t201">"##,
    r#"<x:ClientData ObjectType="Button"><x:Anchor>2, 0, 2, 0, 3, 0, 3, 0</x:Anchor>"#,
    r#"</x:ClientData></v:shape>"#,
);

const HEADER_PICTURE_VML: &str = concat!(
    r#"<xml xmlns:v="urn:schemas-microsoft-com:vml" "#,
    r#"xmlns:o="urn:schemas-microsoft-com:office:office">"#,
    r#"<o:shapelayout v:ext="edit"><o:idmap v:ext="edit" data="2"/></o:shapelayout>"#,
    r##"<v:shape id="LF" type="#_x0000_t75"><v:imagedata o:title="logo"/></v:shape></xml>"##,
);

fn build_vml(cells: &[&str], with_control: bool) -> String {
    let mut shapes: String = cells
        .iter()
        .enumerate()
        .map(|(index, a1)| vml_shape(1025 + index as u32, a1))
        .collect();
    if with_control {
        shapes.push_str(CONTROL_SHAPE);
    }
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

fn write_fixture(path: &Path, fixture: &Fixture<'_>) {
    let mut source = rust_xlsxwriter::Workbook::new();
    let sheet = source.add_worksheet();
    if fixture.with_header_row {
        sheet.write_string(0, 0, "Num").unwrap();
        sheet.write_string(0, 1, "Label").unwrap();
        sheet.write_number(1, 0, 10.0).unwrap();
        sheet.write_string(1, 1, "ten").unwrap();
        sheet.write_number(2, 0, 20.0).unwrap();
        sheet.write_string(2, 1, "twenty").unwrap();
    } else {
        for (row, (number, label)) in [(30.0, "thirty"), (10.0, "ten"), (20.0, "twenty")]
            .into_iter()
            .enumerate()
        {
            sheet.write_number(row as u32, 0, number).unwrap();
            sheet.write_string(row as u32, 1, label).unwrap();
        }
    }
    if fixture.with_text_numbers {
        sheet.write_string(0, 2, "42").unwrap();
        sheet.write_string(1, 2, "99").unwrap();
    }
    if fixture.second_sheet {
        let second = source.add_worksheet();
        second.write_number(0, 0, 1.0).unwrap();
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
        if name == "xl/worksheets/sheet1.xml" {
            let mut xml = String::from_utf8(body).unwrap();
            if !xml.contains("xmlns:r=") {
                xml = xml.replacen(
                    "<worksheet",
                    r#"<worksheet xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships""#,
                    1,
                );
            }
            if fixture.with_array_formula {
                xml = xml.replacen(
                    "</sheetData>",
                    concat!(
                        r#"<row r="4"><c r="C4"><f t="array" ref="C4:C5">A1:A2*2</f><v>60</v></c></row>"#,
                        r#"<row r="5"><c r="C5"><v>20</v></c></row></sheetData>"#,
                    ),
                    1,
                );
            }
            if fixture.with_merge {
                xml = xml.replacen(
                    "</sheetData>",
                    r#"</sheetData><mergeCells count="1"><mergeCell ref="F1:G2"/></mergeCells>"#,
                    1,
                );
            }
            let mut drawings = String::from(r#"<legacyDrawing r:id="rId10"/>"#);
            if fixture.with_header_picture {
                drawings.push_str(r#"<legacyDrawingHF r:id="rId14"/>"#);
            }
            xml = xml.replacen("</worksheet>", &format!("{drawings}</worksheet>"), 1);
            body = xml.into_bytes();
        }
        out.start_file(name, options).unwrap();
        out.write_all(&body).unwrap();
    }

    let mut extra_rels = String::from(concat!(
        r#"<Relationship Id="rId10" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/vmlDrawing" Target="../drawings/vmlDrawing1.vml"/>"#,
        r#"<Relationship Id="rId11" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/comments" Target="../comments1.xml"/>"#,
    ));
    if fixture.threaded.is_some() {
        extra_rels.push_str(
            r#"<Relationship Id="rId12" Type="http://schemas.microsoft.com/office/2017/10/relationships/threadedComment" Target="../threadedComments/threadedComment1.xml"/>"#,
        );
    }
    if fixture.with_header_picture {
        extra_rels.push_str(
            r#"<Relationship Id="rId14" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/vmlDrawing" Target="../drawings/vmlDrawing2.vml"/>"#,
        );
    }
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
    out.start_file("xl/comments1.xml", options).unwrap();
    out.write_all(fixture.comments.as_bytes()).unwrap();
    out.start_file("xl/drawings/vmlDrawing1.vml", options)
        .unwrap();
    let mut vml = build_vml(fixture.vml_cells, fixture.with_form_control);
    if fixture.with_foreign_shape {
        vml = vml.replace("</xml>", "<v:rect/></xml>");
    }
    out.write_all(vml.as_bytes()).unwrap();
    if let Some(threaded) = fixture.threaded {
        out.start_file("xl/threadedComments/threadedComment1.xml", options)
            .unwrap();
        out.write_all(threaded.as_bytes()).unwrap();
    }
    if fixture.with_header_picture {
        out.start_file("xl/drawings/vmlDrawing2.vml", options)
            .unwrap();
        out.write_all(HEADER_PICTURE_VML.as_bytes()).unwrap();
    }
    std::fs::write(path, out.finish().unwrap().into_inner()).unwrap();
}

fn read_part(path: &Path, name: &str) -> String {
    let bytes = std::fs::read(path).unwrap();
    let mut archive = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
    let mut entry = archive.by_name(name).unwrap();
    let mut text = String::new();
    entry.read_to_string(&mut text).unwrap();
    text
}

fn note_summary(book: &Workbook, sheet: SheetId) -> Vec<(CellPos, NoteKind, String)> {
    book.cell_notes(sheet)
        .unwrap()
        .iter()
        .map(|note| (note.at, note.kind, note.text.to_string()))
        .collect()
}

fn save_over(book: &Workbook, path: &Path) {
    let snapshot = book.save_snapshot(path, SaveTarget::Document).unwrap();
    assert!(snapshot.dropped().is_empty(), "{:?}", snapshot.dropped());
    save_xlsx(snapshot).unwrap();
}

const RICH_COMMENTS: &str = concat!(
    r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#,
    r#"<comments xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">"#,
    r#"<authors><author>Alice</author><author>tc</author></authors><commentList>"#,
    r#"<comment ref="A1" authorId="0"><text><t>thirty</t></text></comment>"#,
    r#"<comment ref="A2" authorId="0"><text><t>ten</t></text></comment>"#,
    r#"<comment ref="A3" authorId="0"><text><t>twenty</t></text></comment>"#,
    r#"<comment ref="B2" authorId="0"><text><t>b2 note</t></text></comment>"#,
    r#"<comment ref="B3" authorId="1"><text><t>[Threaded comment]&#10;placeholder</t></text></comment>"#,
    r#"<comment ref="G2" authorId="0"><text><t>inner merge</t></text></comment>"#,
    r#"<comment ref="D10" authorId="0"><text><t>past used</t></text></comment>"#,
    r#"</commentList></comments>"#,
);

const ONE_COMMENT: &str = concat!(
    r#"<comments xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">"#,
    r#"<authors><author>Alice</author></authors><commentList>"#,
    r#"<comment ref="A1" authorId="0"><text><t>one</t></text></comment>"#,
    r#"</commentList></comments>"#,
);

const RICH_THREADED: &str = concat!(
    r#"<ThreadedComments xmlns="http://schemas.microsoft.com/office/spreadsheetml/2018/threadedcomments">"#,
    r#"<threadedComment ref="B3" id="{AA}"><text>reply</text></threadedComment>"#,
    r#"</ThreadedComments>"#,
);

#[test]
fn delete_notes_handles_cells_ranges_whole_lines_merges_threads_and_noops_in_both_readers() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("rich.xlsx");
    write_fixture(
        &path,
        &Fixture {
            with_merge: true,
            comments: RICH_COMMENTS,
            vml_cells: &["A1", "A2", "A3", "B2", "B3", "G2", "D10"],
            threaded: Some(RICH_THREADED),
            ..Fixture::default()
        },
    );

    for reader in [XlsxReader::Fast, XlsxReader::IronCalc] {
        let mut book = open_xlsx_with(&path, reader).unwrap().workbook;

        book.set_input(SHEET, at("E5"), "redo-guard").unwrap();
        book.undo().unwrap();
        assert!(book.can_redo());
        assert_eq!(book.undo_depth(), 0);

        // Empty cell deletes nothing, adds no undo step and leaves redo intact.
        assert_eq!(
            book.delete_notes(SHEET, &[range("E5")]).unwrap(),
            NotesDeleted::default()
        );
        assert_eq!(book.undo_depth(), 0);
        assert!(!book.can_undo());
        assert!(book.can_redo());

        // A threaded comment alone is kept and leaves no undo step.
        assert_eq!(
            book.delete_notes(SHEET, &[range("B3")]).unwrap(),
            NotesDeleted {
                deleted: Vec::new(),
                threads_kept: 1,
            }
        );
        assert_eq!(book.undo_depth(), 0);
        assert!(book.can_redo());

        // Single cell delete.
        assert_eq!(
            book.delete_notes(SHEET, &[range("A1")]).unwrap(),
            NotesDeleted {
                deleted: vec![at("A1")],
                threads_kept: 0,
            }
        );
        assert_eq!(book.undo_depth(), 1);
        assert!(!book.can_redo());

        // Selecting the merged area F1:G2 via F1 deletes the note on inner cell G2.
        assert_eq!(
            book.delete_notes(SHEET, &[range("F1")]).unwrap(),
            NotesDeleted {
                deleted: vec![at("G2")],
                threads_kept: 0,
            }
        );
        assert_eq!(book.undo_depth(), 2);

        // Areas covering plain notes and a threaded comment.
        assert_eq!(
            book.delete_notes(SHEET, &[range("A2:B2"), range("B3")])
                .unwrap(),
            NotesDeleted {
                deleted: vec![at("A2"), at("B2")],
                threads_kept: 1,
            }
        );
        assert_eq!(book.undo_depth(), 3);

        // Whole column A deletes only A3.
        assert_eq!(
            book.delete_notes(SHEET, &[range("A1:A1048576")]).unwrap(),
            NotesDeleted {
                deleted: vec![at("A3")],
                threads_kept: 0,
            }
        );
        assert_eq!(book.undo_depth(), 4);

        // Whole sheet deletes remaining D10 and keeps threaded B3.
        assert_eq!(
            book.delete_notes(SHEET, &[range("A1:XFD1048576")]).unwrap(),
            NotesDeleted {
                deleted: vec![at("D10")],
                threads_kept: 1,
            }
        );
        assert_eq!(book.undo_depth(), 5);
        assert_eq!(
            note_summary(&book, SHEET),
            vec![(at("B3"), NoteKind::Threaded, String::new())]
        );

        while book.can_undo() {
            book.undo().unwrap();
        }
        assert_eq!(book.cell_notes(SHEET).unwrap().len(), 7);
        while book.can_redo() {
            book.redo().unwrap();
        }
        assert_eq!(
            note_summary(&book, SHEET),
            vec![(at("B3"), NoteKind::Threaded, String::new())]
        );
    }
}

#[test]
fn unreadable_notes_cannot_be_deleted_and_do_not_stop_clear_all_in_both_readers() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("unread.xlsx");
    write_fixture(
        &path,
        &Fixture {
            comments: ONE_COMMENT,
            with_foreign_shape: true,
            vml_cells: &["A1"],
            ..Fixture::default()
        },
    );

    for reader in [XlsxReader::Fast, XlsxReader::IronCalc] {
        let mut book = open_xlsx_with(&path, reader).unwrap().workbook;
        assert!(matches!(
            book.delete_notes(SHEET, &[range("A1")]),
            Err(EngineError::NotesUnreadable)
        ));
        assert_eq!(book.input(SHEET, at("A1")), "30");
        assert_eq!(book.undo_depth(), 0);
        for cleared in [range("A1"), range("A1:XFD1")] {
            book.clear_all(SHEET, cleared).unwrap();
            assert_eq!(book.input(SHEET, at("A1")), "");
            assert_eq!(book.undo_depth(), 1);
            book.undo().unwrap();
            assert_eq!(book.input(SHEET, at("A1")), "30");
        }
    }
}

#[test]
fn undo_and_redo_interleave_with_typing_sort_row_insert_ignored_error_and_sheet_delete() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("interleave.xlsx");
    let comments = concat!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#,
        r#"<comments xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">"#,
        r#"<authors><author>Alice</author></authors><commentList>"#,
        r#"<comment ref="A1" authorId="0"><text><t>thirty</t></text></comment>"#,
        r#"<comment ref="A2" authorId="0"><text><t>ten</t></text></comment>"#,
        r#"<comment ref="A3" authorId="0"><text><t>twenty</t></text></comment>"#,
        r#"<comment ref="D1" authorId="0"><text><t>d1</t></text></comment>"#,
        r#"<comment ref="D2" authorId="0"><text><t>d2</t></text></comment>"#,
        r#"</commentList></comments>"#,
    );
    write_fixture(
        &path,
        &Fixture {
            second_sheet: true,
            with_text_numbers: true,
            comments,
            vml_cells: &["A1", "A2", "A3", "D1", "D2"],
            ..Fixture::default()
        },
    );

    #[derive(Debug, PartialEq, Eq)]
    struct InterleaveState {
        notes: Vec<(CellPos, NoteKind, String)>,
        e1: String,
        c1_ignored: bool,
        c2_ignored: bool,
        c3_ignored: bool,
        sheets: usize,
    }
    let snapshot = |book: &Workbook| InterleaveState {
        notes: note_summary(book, SHEET),
        e1: book.input(SHEET, at("E1")),
        c1_ignored: book.number_text_ignored(SHEET, at("C1")),
        c2_ignored: book.number_text_ignored(SHEET, at("C2")),
        c3_ignored: book.number_text_ignored(SHEET, at("C3")),
        sheets: book.sheets().len(),
    };

    for reader in [XlsxReader::Fast, XlsxReader::IronCalc] {
        let mut book = open_xlsx_with(&path, reader).unwrap().workbook;
        let mut states = vec![snapshot(&book)];

        book.delete_notes(SHEET, &[range("D1")]).unwrap();
        states.push(snapshot(&book));

        book.set_input(SHEET, at("E1"), "typed").unwrap();
        states.push(snapshot(&book));

        book.delete_notes(SHEET, &[range("D2")]).unwrap();
        states.push(snapshot(&book));

        book.sort(SHEET, range("A1:B3"), ColIdx::new(0).unwrap(), false)
            .unwrap();
        states.push(snapshot(&book));

        // After ascending sort, "ten" moved to A1.
        book.delete_notes(SHEET, &[range("A1")]).unwrap();
        states.push(snapshot(&book));

        book.insert_rows(SHEET, RowIdx::new(1).unwrap(), 1).unwrap();
        states.push(snapshot(&book));

        assert_eq!(
            book.ignore_number_text(SHEET, &[at("C1")], true).unwrap(),
            1
        );
        states.push(snapshot(&book));

        // Row insert moved "twenty" from A2 to A3.
        book.delete_notes(SHEET, &[range("A3")]).unwrap();
        states.push(snapshot(&book));

        // Row insert shifted C2 ("99") down to C3; ignore it after the delete.
        assert_eq!(
            book.ignore_number_text(SHEET, &[at("C3")], false).unwrap(),
            1
        );
        states.push(snapshot(&book));

        book.delete_sheet(SECOND).unwrap();
        states.push(snapshot(&book));

        // Row insert moved "thirty" from A3 to A4.
        book.delete_notes(SHEET, &[range("A4")]).unwrap();
        states.push(snapshot(&book));
        assert!(book.cell_notes(SHEET).unwrap().is_empty());

        for expected in states[..states.len() - 1].iter().rev() {
            book.undo().unwrap();
            assert_eq!(&snapshot(&book), expected);
        }
        assert!(!book.can_undo());

        for expected in &states[1..] {
            book.redo().unwrap();
            assert_eq!(&snapshot(&book), expected);
        }
        assert!(!book.can_redo());
    }
}

#[test]
fn save_reopen_and_undo_after_save_for_one_of_several_and_last_note() {
    let dir = tempfile::tempdir().unwrap();
    let multi_path = dir.path().join("multi.xlsx");
    let multi_comments = concat!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#,
        r#"<comments xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">"#,
        r#"<authors><author>Alice</author></authors><commentList>"#,
        r#"<comment ref="A1" authorId="0"><text><t>first</t></text></comment>"#,
        r#"<comment ref="A2" authorId="0"><text><r><rPr><b/></rPr><t>kept-bytes</t></r></text></comment>"#,
        r#"</commentList></comments>"#,
    );
    write_fixture(
        &multi_path,
        &Fixture {
            comments: multi_comments,
            vml_cells: &["A1", "A2"],
            ..Fixture::default()
        },
    );

    let mut book = open_xlsx_with(&multi_path, XlsxReader::Fast)
        .unwrap()
        .workbook;
    book.delete_notes(SHEET, &[range("A1")]).unwrap();
    save_over(&book, &multi_path);

    let saved_comments = read_part(&multi_path, "xl/comments1.xml");
    assert!(!saved_comments.contains(r#"ref="A1""#));
    assert!(saved_comments.contains(
        r#"<comment ref="A2" authorId="0"><text><r><rPr><b/></rPr><t>kept-bytes</t></r></text></comment>"#
    ));
    let reopened = open_xlsx(&multi_path).unwrap().workbook;
    assert_eq!(
        note_summary(&reopened, SHEET),
        vec![(at("A2"), NoteKind::Note, "kept-bytes".to_string())]
    );

    // Undo after save and save again brings the deleted note back.
    book.undo().unwrap();
    save_over(&book, &multi_path);
    let restored = open_xlsx(&multi_path).unwrap().workbook;
    assert_eq!(
        note_summary(&restored, SHEET),
        vec![
            (at("A1"), NoteKind::Note, "first".to_string()),
            (at("A2"), NoteKind::Note, "kept-bytes".to_string()),
        ]
    );

    // Delete the last note of a sheet, save, reopen cleanly, undo and save again.
    let single_path = dir.path().join("single.xlsx");
    let single_comments = concat!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#,
        r#"<comments xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">"#,
        r#"<authors><author>Alice</author></authors><commentList>"#,
        r#"<comment ref="A1" authorId="0"><text><t>only</t></text></comment>"#,
        r#"</commentList></comments>"#,
    );
    write_fixture(
        &single_path,
        &Fixture {
            comments: single_comments,
            vml_cells: &["A1"],
            ..Fixture::default()
        },
    );

    let mut single = open_xlsx_with(&single_path, XlsxReader::Fast)
        .unwrap()
        .workbook;
    single.delete_notes(SHEET, &[range("A1")]).unwrap();
    save_over(&single, &single_path);

    let empty_comments = read_part(&single_path, "xl/comments1.xml");
    let empty_vml = read_part(&single_path, "xl/drawings/vmlDrawing1.vml");
    assert!(roxmltree::Document::parse(&empty_comments).is_ok());
    assert!(roxmltree::Document::parse(&empty_vml).is_ok());
    assert!(!empty_comments.contains("<comment "));
    assert!(!empty_vml.contains("ObjectType=\"Note\""));

    let mut reopened_empty = open_xlsx(&single_path).unwrap().workbook;
    assert!(reopened_empty.cell_notes(SHEET).unwrap().is_empty());
    assert_eq!(
        reopened_empty.delete_notes(SHEET, &[range("A1")]).unwrap(),
        NotesDeleted::default()
    );

    single.undo().unwrap();
    save_over(&single, &single_path);
    let reopened_back = open_xlsx(&single_path).unwrap().workbook;
    assert_eq!(
        note_summary(&reopened_back, SHEET),
        vec![(at("A1"), NoteKind::Note, "only".to_string())]
    );
}

#[test]
fn deleting_notes_keeps_header_picture_form_control_and_threaded_comment_and_standard_warning() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("beside.xlsx");
    let comments = concat!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#,
        r#"<comments xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">"#,
        r#"<authors><author>Alice</author><author>tc</author></authors><commentList>"#,
        r#"<comment ref="A1" authorId="0"><text><t>gone</t></text></comment>"#,
        r#"<comment ref="B3" authorId="1"><text><t>[Threaded comment]&#10;placeholder</t></text></comment>"#,
        r#"</commentList></comments>"#,
    );
    write_fixture(
        &path,
        &Fixture {
            with_header_picture: true,
            with_form_control: true,
            comments,
            vml_cells: &["A1", "B3"],
            threaded: Some(RICH_THREADED),
            ..Fixture::default()
        },
    );

    // Standard reader deletes from the shown list with undo, while keeping the comments warning.
    let mut standard = open_xlsx_with(&path, XlsxReader::IronCalc)
        .unwrap()
        .workbook;
    assert_eq!(
        standard.delete_notes(SHEET, &[range("A1")]).unwrap(),
        NotesDeleted {
            deleted: vec![at("A1")],
            threads_kept: 0,
        }
    );
    assert_eq!(
        note_summary(&standard, SHEET),
        vec![(at("B3"), NoteKind::Threaded, String::new())]
    );
    let target = dir.path().join("standard-out.xlsx");
    let snap = standard
        .save_snapshot(&target, SaveTarget::Document)
        .unwrap();
    assert!(snap.dropped().contains(&Unsupported::Comments));
    standard.undo().unwrap();
    assert_eq!(standard.cell_notes(SHEET).unwrap().len(), 2);

    let mut fast = open_xlsx_with(&path, XlsxReader::Fast).unwrap().workbook;
    assert_eq!(
        fast.delete_notes(SHEET, &[range("A1:B3")]).unwrap(),
        NotesDeleted {
            deleted: vec![at("A1")],
            threads_kept: 1,
        }
    );
    save_over(&fast, &path);

    let saved_vml = read_part(&path, "xl/drawings/vmlDrawing1.vml");
    assert!(saved_vml.contains("ObjectType=\"Button\""));
    assert!(saved_vml.contains("ObjectType=\"Note\""));
    assert_eq!(
        read_part(&path, "xl/drawings/vmlDrawing2.vml"),
        HEADER_PICTURE_VML
    );
    assert!(read_part(&path, "xl/worksheets/sheet1.xml").contains("legacyDrawingHF"));
    let saved_comments = read_part(&path, "xl/comments1.xml");
    assert!(!saved_comments.contains(r#"ref="A1""#));
    assert!(saved_comments.contains(r#"ref="B3""#));
    assert_eq!(
        read_part(&path, "xl/threadedComments/threadedComment1.xml"),
        RICH_THREADED
    );

    let reopened = open_xlsx(&path).unwrap().workbook;
    assert_eq!(
        note_summary(&reopened, SHEET),
        vec![(at("B3"), NoteKind::Threaded, String::new())]
    );

    // Deleting the last note with a header picture and form control keeps both intact.
    let last_path = dir.path().join("beside-last.xlsx");
    let last_comments = concat!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#,
        r#"<comments xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">"#,
        r#"<authors><author>Alice</author></authors><commentList>"#,
        r#"<comment ref="A1" authorId="0"><text><t>last</t></text></comment>"#,
        r#"</commentList></comments>"#,
    );
    write_fixture(
        &last_path,
        &Fixture {
            with_header_picture: true,
            with_form_control: true,
            comments: last_comments,
            vml_cells: &["A1"],
            ..Fixture::default()
        },
    );
    let mut last = open_xlsx_with(&last_path, XlsxReader::Fast)
        .unwrap()
        .workbook;
    last.delete_notes(SHEET, &[range("A1")]).unwrap();
    save_over(&last, &last_path);
    let last_vml = read_part(&last_path, "xl/drawings/vmlDrawing1.vml");
    assert!(last_vml.contains("ObjectType=\"Button\""));
    assert!(!last_vml.contains("ObjectType=\"Note\""));
    assert_eq!(
        read_part(&last_path, "xl/drawings/vmlDrawing2.vml"),
        HEADER_PICTURE_VML
    );
    assert!(read_part(&last_path, "xl/worksheets/sheet1.xml").contains("legacyDrawingHF"));
}

#[test]
fn clear_all_deletes_notes_in_one_step_including_past_used_range_and_filtered_rows() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("clear.xlsx");
    let comments = concat!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#,
        r#"<comments xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">"#,
        r#"<authors><author>Alice</author></authors><commentList>"#,
        r#"<comment ref="A1" authorId="0"><text><t>a1</t></text></comment>"#,
        r#"<comment ref="A2" authorId="0"><text><t>a2</t></text></comment>"#,
        r#"<comment ref="Z50" authorId="0"><text><t>far</t></text></comment>"#,
        r#"</commentList></comments>"#,
    );
    write_fixture(
        &path,
        &Fixture {
            comments,
            vml_cells: &["A1", "A2", "Z50"],
            ..Fixture::default()
        },
    );

    for reader in [XlsxReader::Fast, XlsxReader::IronCalc] {
        let mut book = open_xlsx_with(&path, reader).unwrap().workbook;
        book.apply_style(SHEET, range("A1"), StyleChange::Bold(true))
            .unwrap();

        // Clear contents and Clear formats leave notes untouched.
        book.clear(SHEET, range("A1")).unwrap();
        book.clear_formats(SHEET, range("A1")).unwrap();
        assert_eq!(book.cell_notes(SHEET).unwrap().len(), 3);
        book.undo().unwrap();
        book.undo().unwrap();

        // Clear all deletes value, format and note in one undo step.
        let depth = book.undo_depth();
        book.clear_all(SHEET, range("A1")).unwrap();
        assert_eq!(book.undo_depth(), depth + 1);
        assert_eq!(book.input(SHEET, at("A1")), "");
        assert!(!book.cell(SHEET, at("A1")).style.bold);
        assert_eq!(book.cell_notes(SHEET).unwrap().len(), 2);
        book.undo().unwrap();
        assert_eq!(book.input(SHEET, at("A1")), "30");
        assert!(book.cell(SHEET, at("A1")).style.bold);
        assert_eq!(book.cell_notes(SHEET).unwrap().len(), 3);

        // Clear all past the used range deletes the note in one undo step.
        let depth = book.undo_depth();
        book.clear_all(SHEET, range("Z50")).unwrap();
        assert_eq!(book.undo_depth(), depth + 1);
        assert_eq!(book.cell_notes(SHEET).unwrap().len(), 2);
        book.undo().unwrap();
        assert_eq!(book.cell_notes(SHEET).unwrap().len(), 3);

        // Clear all on a whole column is one undo step for cells, formats and notes.
        let depth = book.undo_depth();
        book.clear_all(SHEET, range("A1:A1048576")).unwrap();
        assert_eq!(book.undo_depth(), depth + 1);
        assert_eq!(book.input(SHEET, at("A1")), "");
        assert_eq!(
            note_summary(&book, SHEET),
            vec![(at("Z50"), NoteKind::Note, "far".to_string())]
        );
        book.undo().unwrap();
        assert_eq!(book.input(SHEET, at("A1")), "30");
        assert_eq!(book.cell_notes(SHEET).unwrap().len(), 3);
    }

    // Filtered Clear all skips notes on rows hidden by the AutoFilter.
    let filter_path = dir.path().join("filter-clear.xlsx");
    let filter_comments = concat!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#,
        r#"<comments xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">"#,
        r#"<authors><author>Alice</author></authors><commentList>"#,
        r#"<comment ref="A2" authorId="0"><text><t>hidden</t></text></comment>"#,
        r#"<comment ref="A3" authorId="0"><text><t>visible</t></text></comment>"#,
        r#"</commentList></comments>"#,
    );
    write_fixture(
        &filter_path,
        &Fixture {
            with_header_row: true,
            comments: filter_comments,
            vml_cells: &["A2", "A3"],
            ..Fixture::default()
        },
    );
    let mut filtered = open_xlsx_with(&filter_path, XlsxReader::Fast)
        .unwrap()
        .workbook;
    filtered.toggle_auto_filter(SHEET, range("A1:B3")).unwrap();
    filtered
        .set_column_filter(
            SHEET,
            ColIdx::new(0).unwrap(),
            Some(ShownValues {
                values: vec!["20".to_string()],
                blanks: false,
            }),
        )
        .unwrap();
    let depth = filtered.undo_depth();
    filtered.clear_all(SHEET, range("A2:A3")).unwrap();
    assert_eq!(filtered.undo_depth(), depth + 1);
    assert_eq!(
        note_summary(&filtered, SHEET),
        vec![(at("A2"), NoteKind::Note, "hidden".to_string())]
    );
    filtered.undo().unwrap();
    assert_eq!(filtered.cell_notes(SHEET).unwrap().len(), 2);
}

#[test]
fn hibernation_recovery_copy_and_undo_limit_preserve_note_deletions() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("hib.xlsx");
    let comments = concat!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#,
        r#"<comments xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">"#,
        r#"<authors><author>Alice</author></authors><commentList>"#,
        r#"<comment ref="A1" authorId="0"><text><t>one</t></text></comment>"#,
        r#"<comment ref="A2" authorId="0"><text><t>two</t></text></comment>"#,
        r#"</commentList></comments>"#,
    );
    write_fixture(
        &path,
        &Fixture {
            comments,
            vml_cells: &["A1", "A2"],
            ..Fixture::default()
        },
    );

    let mut book = open_xlsx_with(&path, XlsxReader::Fast).unwrap().workbook;
    book.delete_notes(SHEET, &[range("A1")]).unwrap();

    // Recovery copy reflects deleted notes and preserves remaining ones.
    let copy_path = dir.path().join("autosave-1-1-0.xlsx");
    let copy_snap = book.save_snapshot(&copy_path, SaveTarget::Copy).unwrap();
    save_xlsx(copy_snap).unwrap();
    let recovered = open_xlsx(&copy_path).unwrap().workbook;
    assert_eq!(
        note_summary(&recovered, SHEET),
        vec![(at("A2"), NoteKind::Note, "two".to_string())]
    );

    // Hibernation and wake preserve the empty step and carried snapshot for undo/redo.
    let dump = dir.path().join("book.zkh");
    let kept = book.hibernate(&dump).unwrap();
    let mut woken = Workbook::wake(&dump, &kept).unwrap();
    assert_eq!(
        note_summary(&woken, SHEET),
        vec![(at("A2"), NoteKind::Note, "two".to_string())]
    );
    woken.undo().unwrap();
    assert_eq!(
        note_summary(&woken, SHEET),
        vec![
            (at("A1"), NoteKind::Note, "one".to_string()),
            (at("A2"), NoteKind::Note, "two".to_string()),
        ]
    );
    woken.redo().unwrap();
    assert_eq!(
        note_summary(&woken, SHEET),
        vec![(at("A2"), NoteKind::Note, "two".to_string())]
    );

    // Undo limit drops an old note-delete step cleanly when a new edit exceeds it.
    woken.limit_undo_history(1);
    assert_eq!(woken.dropped_undo_steps(), 0);
    woken.delete_notes(SHEET, &[range("A2")]).unwrap();
    assert_eq!(woken.dropped_undo_steps(), 1);
    woken.undo().unwrap();
    assert_eq!(
        note_summary(&woken, SHEET),
        vec![(at("A2"), NoteKind::Note, "two".to_string())]
    );
    assert!(!woken.can_undo());
}

#[test]
fn clear_all_over_two_noted_areas_undoes_and_redoes_both_notes() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("two-areas.xlsx");
    let comments = concat!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#,
        r#"<comments xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">"#,
        r#"<authors><author>Alice</author></authors><commentList>"#,
        r#"<comment ref="A1" authorId="0"><text><t>first</t></text></comment>"#,
        r#"<comment ref="B2" authorId="0"><text><t>second</t></text></comment>"#,
        r#"<comment ref="D10" authorId="0"><text><t>kept</t></text></comment>"#,
        r#"</commentList></comments>"#,
    );
    write_fixture(
        &path,
        &Fixture {
            comments,
            vml_cells: &["A1", "B2", "D10"],
            ..Fixture::default()
        },
    );

    let all_three = vec![
        (at("A1"), NoteKind::Note, "first".to_string()),
        (at("B2"), NoteKind::Note, "second".to_string()),
        (at("D10"), NoteKind::Note, "kept".to_string()),
    ];
    let kept_only = vec![(at("D10"), NoteKind::Note, "kept".to_string())];

    for reader in [XlsxReader::Fast, XlsxReader::IronCalc] {
        // Through the multi-area engine path the app uses.
        let mut book = open_xlsx_with(&path, reader).unwrap().workbook;
        let depth = book.undo_depth();
        book.clear_all_areas(SHEET, &[range("A1"), range("B2")])
            .unwrap();
        assert_eq!(book.undo_depth(), depth + 1);
        assert_eq!(book.input(SHEET, at("A1")), "");
        assert_eq!(book.input(SHEET, at("B2")), "");
        assert_eq!(note_summary(&book, SHEET), kept_only);

        book.undo().unwrap();
        assert_eq!(book.input(SHEET, at("A1")), "30");
        assert_eq!(book.input(SHEET, at("B2")), "ten");
        assert_eq!(note_summary(&book, SHEET), all_three);

        book.redo().unwrap();
        assert_eq!(book.input(SHEET, at("A1")), "");
        assert_eq!(book.input(SHEET, at("B2")), "");
        assert_eq!(note_summary(&book, SHEET), kept_only);

        // Through two sequential `clear_all` calls inside one undo step (folds two snapshots).
        let mut grouped = open_xlsx_with(&path, reader).unwrap().workbook;
        let depth = grouped.undo_depth();
        grouped
            .as_one_undo_step(|book| {
                book.clear_all(SHEET, range("A1"))?;
                book.clear_all(SHEET, range("B2"))
            })
            .unwrap();
        assert_eq!(grouped.undo_depth(), depth + 1);
        assert_eq!(note_summary(&grouped, SHEET), kept_only);

        grouped.undo().unwrap();
        assert_eq!(note_summary(&grouped, SHEET), all_three);

        grouped.redo().unwrap();
        assert_eq!(note_summary(&grouped, SHEET), kept_only);
    }
}

#[test]
fn clear_all_refused_on_partial_array_in_later_area_keeps_earlier_note_and_adds_no_step() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("partial-array.xlsx");
    let comments = concat!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#,
        r#"<comments xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">"#,
        r#"<authors><author>Alice</author></authors><commentList>"#,
        r#"<comment ref="A1" authorId="0"><text><t>first</t></text></comment>"#,
        r#"<comment ref="B2" authorId="0"><text><t>second</t></text></comment>"#,
        r#"</commentList></comments>"#,
    );
    write_fixture(
        &path,
        &Fixture {
            with_array_formula: true,
            comments,
            vml_cells: &["A1", "B2"],
            ..Fixture::default()
        },
    );

    let before_notes = vec![
        (at("A1"), NoteKind::Note, "first".to_string()),
        (at("B2"), NoteKind::Note, "second".to_string()),
    ];

    for reader in [XlsxReader::Fast, XlsxReader::IronCalc] {
        let mut book = open_xlsx_with(&path, reader).unwrap().workbook;
        assert!(
            book.clear_all_areas(SHEET, &[range("A1"), range("C5")])
                .is_err()
        );
        assert_eq!(book.input(SHEET, at("A1")), "30");
        assert_eq!(book.cell(SHEET, at("C4")).text, "60");
        assert_eq!(book.cell(SHEET, at("C5")).text, "20");
        assert_eq!(note_summary(&book, SHEET), before_notes);
        assert_eq!(book.undo_depth(), 0);
        assert!(!book.can_undo());

        // When the earlier area already deleted its note before the later area is refused.
        let refused = book.as_one_undo_step_or_nothing(|book| {
            book.clear_all(SHEET, range("A1"))?;
            book.clear_all(SHEET, range("C5"))
        });
        assert!(refused.is_err());
        assert_eq!(book.input(SHEET, at("A1")), "30");
        assert_eq!(book.cell(SHEET, at("C4")).text, "60");
        assert_eq!(book.cell(SHEET, at("C5")).text, "20");
        assert_eq!(note_summary(&book, SHEET), before_notes);
        assert_eq!(book.undo_depth(), 0);
        assert!(!book.can_undo());
    }
}

#[test]
fn abandoned_edit_group_after_note_delete_restores_notes_and_keeps_undo_and_redo() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("abandon.xlsx");
    let comments = concat!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#,
        r#"<comments xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">"#,
        r#"<authors><author>Alice</author></authors><commentList>"#,
        r#"<comment ref="A1" authorId="0"><text><t>one</t></text></comment>"#,
        r#"<comment ref="A2" authorId="0"><text><t>two</t></text></comment>"#,
        r#"<comment ref="B2" authorId="0"><text><t>three</t></text></comment>"#,
        r#"</commentList></comments>"#,
    );
    write_fixture(
        &path,
        &Fixture {
            comments,
            vml_cells: &["A1", "A2", "B2"],
            ..Fixture::default()
        },
    );

    let all_three = vec![
        (at("A1"), NoteKind::Note, "one".to_string()),
        (at("A2"), NoteKind::Note, "two".to_string()),
        (at("B2"), NoteKind::Note, "three".to_string()),
    ];
    let after_a1 = vec![
        (at("A2"), NoteKind::Note, "two".to_string()),
        (at("B2"), NoteKind::Note, "three".to_string()),
    ];
    let only_b2 = vec![(at("B2"), NoteKind::Note, "three".to_string())];

    for reader in [XlsxReader::Fast, XlsxReader::IronCalc] {
        let mut book = open_xlsx_with(&path, reader).unwrap().workbook;
        book.delete_notes(SHEET, &[range("A1")]).unwrap();
        book.delete_notes(SHEET, &[range("A2")]).unwrap();
        book.undo().unwrap();
        assert_eq!(book.undo_depth(), 1);
        assert!(book.can_undo());
        assert!(book.can_redo());
        assert_eq!(note_summary(&book, SHEET), after_a1);

        let abandoned = book.as_one_undo_step_or_nothing(|book| {
            book.delete_notes(SHEET, &[range("B2")])?;
            book.delete_notes(SHEET, &[range("A2")])?;
            Err::<(), _>(EngineError::Rejected("taken back".to_string()))
        });
        assert!(abandoned.is_err());
        assert_eq!(note_summary(&book, SHEET), after_a1);
        assert_eq!(book.undo_depth(), 1);
        assert!(book.can_undo());
        assert!(book.can_redo());

        book.redo().unwrap();
        assert_eq!(note_summary(&book, SHEET), only_b2);
        book.undo().unwrap();
        assert_eq!(note_summary(&book, SHEET), after_a1);
        book.undo().unwrap();
        assert_eq!(note_summary(&book, SHEET), all_three);
        book.redo().unwrap();
        assert_eq!(note_summary(&book, SHEET), after_a1);
        book.redo().unwrap();
        assert_eq!(note_summary(&book, SHEET), only_b2);
    }
}

const SELECTION_GRID: u32 = 12;

fn prop_row() -> impl Strategy<Value = RowIdx> {
    prop_oneof![
        8 => (0..SELECTION_GRID).prop_map(|row| RowIdx::clamped(i64::from(row))),
        1 => Just(RowIdx::LAST),
    ]
}

fn prop_col() -> impl Strategy<Value = ColIdx> {
    prop_oneof![
        8 => (0..SELECTION_GRID).prop_map(|col| ColIdx::clamped(i64::from(col))),
        1 => Just(ColIdx::LAST),
    ]
}

fn prop_pos() -> impl Strategy<Value = CellPos> {
    (prop_row(), prop_col()).prop_map(|(row, col)| CellPos::new(row, col))
}

fn prop_note() -> impl Strategy<Value = CellNote> {
    (prop_pos(), any::<bool>()).prop_map(|(at, threaded)| CellNote {
        at,
        author: None,
        text: Arc::from(""),
        kind: if threaded {
            NoteKind::Threaded
        } else {
            NoteKind::Note
        },
    })
}

fn prop_area() -> impl Strategy<Value = Range> {
    let last_row = RowIdx::LAST;
    let last_col = ColIdx::LAST;
    prop_oneof![
        4 => (prop_pos(), prop_pos()).prop_map(|(a, b)| Range::new(a, b)),
        1 => (prop_col(), prop_col()).prop_map(move |(c1, c2)| {
            Range::new(CellPos::new(RowIdx::default(), c1), CellPos::new(last_row, c2))
        }),
        1 => (prop_row(), prop_row()).prop_map(move |(r1, r2)| {
            Range::new(CellPos::new(r1, ColIdx::default()), CellPos::new(r2, last_col))
        }),
        1 => Just(Range::new(CellPos::default(), CellPos::new(last_row, last_col))),
    ]
}

fn prop_disjoint_merges() -> impl Strategy<Value = Vec<Range>> {
    prop::collection::vec((prop_pos(), prop_pos()), 0..16).prop_map(|pairs| {
        let mut merges: Vec<Range> = Vec::new();
        for (a, b) in pairs {
            let candidate = Range::new(a, b);
            if candidate.cell_count() > 1
                && !merges
                    .iter()
                    .any(|existing| existing.intersects(&candidate))
            {
                merges.push(candidate);
            }
        }
        merges
    })
}

fn selected_one_by_one(
    notes: &[CellNote],
    areas: &[Range],
    merges: &[Range],
) -> Vec<(usize, RowIdx)> {
    notes
        .iter()
        .enumerate()
        .filter_map(
            |(place, note)| match merges.iter().find(|merge| merge.contains(note.at)) {
                Some(merge) => areas
                    .iter()
                    .any(|area| area.intersects(merge))
                    .then_some((place, merge.start.row)),
                None => areas
                    .iter()
                    .any(|area| area.contains(note.at))
                    .then_some((place, note.at.row)),
            },
        )
        .collect()
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 512, ..ProptestConfig::default() })]

    #[test]
    fn the_notes_of_a_selection_are_those_found_one_by_one(
        mut notes in prop::collection::vec(prop_note(), 0..32),
        merges in prop_disjoint_merges(),
        areas in prop::collection::vec(prop_area(), 0..16),
    ) {
        notes.sort_by_key(|note| (note.at.row, note.at.col));
        let expected = selected_one_by_one(&notes, &areas, &merges);
        let deletable = expected
            .iter()
            .any(|&(place, _)| notes[place].kind == NoteKind::Note);
        prop_assert_eq!(selects_deletable_note(&notes, &areas, &merges), deletable);
        let selected: Vec<_> = selected_notes(&notes, &areas, &merges).into_iter().collect();
        prop_assert_eq!(selected, expected);
    }
}

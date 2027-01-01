use std::io::{Cursor, Read, Write};
use std::path::Path;
use std::sync::Arc;

use zenkai_types::{CellNote, CellPos, ColIdx, NoteKind, Range, RowIdx, SheetId, ThreadComment};

use crate::duplicates::HeaderRow;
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

fn note(a1: &str, author: Option<&str>, text: &str, kind: NoteKind) -> CellNote {
    CellNote {
        at: at(a1),
        author: author.map(Arc::from),
        text: Arc::from(text),
        kind,
        styled: false,
        thread: if kind == NoteKind::Threaded {
            Arc::from([ThreadComment {
                author: None,
                text: Arc::from("reply"),
            }])
        } else {
            Arc::default()
        },
    }
}

#[derive(Default)]
struct FixtureOptions {
    second_sheet: bool,
    with_drawing: bool,
    with_table: bool,
    duplicate_row: bool,
}

fn base_xlsx(options: &FixtureOptions) -> Vec<u8> {
    let mut source = rust_xlsxwriter::Workbook::new();
    let sheet = source.add_worksheet();
    if options.duplicate_row {
        for (row, (number, label)) in [
            (30.0, "thirty"),
            (10.0, "ten"),
            (10.0, "ten"),
            (20.0, "twenty"),
        ]
        .into_iter()
        .enumerate()
        {
            sheet.write_number(row as u32, 0, number).unwrap();
            sheet.write_string(row as u32, 1, label).unwrap();
        }
    } else {
        for (row, (number, label)) in [(30.0, "thirty"), (10.0, "ten"), (20.0, "twenty")]
            .into_iter()
            .enumerate()
        {
            sheet.write_number(row as u32, 0, number).unwrap();
            sheet.write_string(row as u32, 1, label).unwrap();
        }
    }
    if options.with_table {
        let table = rust_xlsxwriter::Table::new();
        sheet.add_table(4, 0, 6, 1, &table).unwrap();
    }
    if options.second_sheet {
        let second = source.add_worksheet();
        second.write_number(0, 0, 1.0).unwrap();
        second.write_number(1, 0, 2.0).unwrap();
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

fn write_xlsx_with(
    path: &Path,
    comments: &str,
    vml: &str,
    threaded: Option<&str>,
    options: &FixtureOptions,
) {
    let base = base_xlsx(options);
    let mut archive = zip::ZipArchive::new(Cursor::new(base)).unwrap();
    let mut out = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let zip_options = zip::write::FileOptions::default();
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
            let mut injected = String::new();
            if options.with_drawing {
                injected.push_str(r#"<drawing r:id="rId13"/>"#);
            }
            injected.push_str(r#"<legacyDrawing r:id="rId10"/>"#);
            if let Some(table_pos) = xml.find("<tableParts") {
                xml.insert_str(table_pos, &injected);
            } else {
                xml = xml.replacen("</worksheet>", &format!("{injected}</worksheet>"), 1);
            }
            body = xml.into_bytes();
        }
        out.start_file(name, zip_options).unwrap();
        out.write_all(&body).unwrap();
    }
    let mut extra_rels = String::from(concat!(
        r#"<Relationship Id="rId10" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/vmlDrawing" Target="../drawings/vmlDrawing1.vml"/>"#,
        r#"<Relationship Id="rId11" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/comments" Target="../comments1.xml"/>"#,
    ));
    if threaded.is_some() {
        extra_rels.push_str(
            r#"<Relationship Id="rId12" Type="http://schemas.microsoft.com/office/2017/10/relationships/threadedComment" Target="../threadedComments/threadedComment1.xml"/>"#,
        );
    }
    if options.with_drawing {
        extra_rels.push_str(
            r#"<Relationship Id="rId13" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/drawing" Target="../drawings/drawing1.xml"/>"#,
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
    out.start_file("xl/worksheets/_rels/sheet1.xml.rels", zip_options)
        .unwrap();
    out.write_all(rels.as_bytes()).unwrap();
    out.start_file("xl/comments1.xml", zip_options).unwrap();
    out.write_all(comments.as_bytes()).unwrap();
    out.start_file("xl/drawings/vmlDrawing1.vml", zip_options)
        .unwrap();
    out.write_all(vml.as_bytes()).unwrap();
    if let Some(threaded) = threaded {
        out.start_file("xl/threadedComments/threadedComment1.xml", zip_options)
            .unwrap();
        out.write_all(threaded.as_bytes()).unwrap();
    }
    if options.with_drawing {
        out.start_file("xl/drawings/drawing1.xml", zip_options)
            .unwrap();
        out.write_all(
            br#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><xdr:wsDr xmlns:xdr="http://schemas.openxmlformats.org/drawingml/2006/spreadsheetDrawing"/>"#,
        )
        .unwrap();
    }
    std::fs::write(path, out.finish().unwrap().into_inner()).unwrap();
}

fn write_xlsx_with_notes(path: &Path, comments: &str, vml: &str, threaded: Option<&str>) {
    write_xlsx_with(path, comments, vml, threaded, &FixtureOptions::default());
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
    let rows_inserted = [
        note("A1", Some("Alice"), "thirty note", NoteKind::Note),
        note("A4", Some("Alice"), "ten note", NoteKind::Note),
        note("A5", None, "twenty note", NoteKind::Note),
        note("B5", None, "", NoteKind::Threaded),
    ];
    assert_eq!(&*book.cell_notes(SHEET).unwrap(), rows_inserted);
    book.undo().unwrap();
    assert_eq!(
        &*book.cell_notes(SHEET).unwrap(),
        expected_initial().as_slice()
    );
    book.redo().unwrap();
    assert_eq!(&*book.cell_notes(SHEET).unwrap(), rows_inserted);
    book.undo().unwrap();

    book.delete_rows(SHEET, RowIdx::new(1).unwrap(), 1).unwrap();
    let rows_deleted = [
        note("A1", Some("Alice"), "thirty note", NoteKind::Note),
        note("A2", None, "twenty note", NoteKind::Note),
        note("B2", None, "", NoteKind::Threaded),
    ];
    assert_eq!(&*book.cell_notes(SHEET).unwrap(), rows_deleted);
    book.undo().unwrap();
    assert_eq!(
        &*book.cell_notes(SHEET).unwrap(),
        expected_initial().as_slice()
    );
    book.redo().unwrap();
    assert_eq!(&*book.cell_notes(SHEET).unwrap(), rows_deleted);
    book.undo().unwrap();

    book.insert_columns(SHEET, ColIdx::new(1).unwrap(), 2)
        .unwrap();
    let cols_inserted = [
        note("A1", Some("Alice"), "thirty note", NoteKind::Note),
        note("A2", Some("Alice"), "ten note", NoteKind::Note),
        note("A3", None, "twenty note", NoteKind::Note),
        note("D3", None, "", NoteKind::Threaded),
    ];
    assert_eq!(&*book.cell_notes(SHEET).unwrap(), cols_inserted);
    book.undo().unwrap();
    assert_eq!(
        &*book.cell_notes(SHEET).unwrap(),
        expected_initial().as_slice()
    );
    book.redo().unwrap();
    assert_eq!(&*book.cell_notes(SHEET).unwrap(), cols_inserted);
    book.undo().unwrap();

    book.delete_columns(SHEET, ColIdx::new(1).unwrap(), 1)
        .unwrap();
    let cols_deleted = [
        note("A1", Some("Alice"), "thirty note", NoteKind::Note),
        note("A2", Some("Alice"), "ten note", NoteKind::Note),
        note("A3", None, "twenty note", NoteKind::Note),
    ];
    assert_eq!(&*book.cell_notes(SHEET).unwrap(), cols_deleted);
    book.undo().unwrap();
    assert_eq!(
        &*book.cell_notes(SHEET).unwrap(),
        expected_initial().as_slice()
    );
    book.redo().unwrap();
    assert_eq!(&*book.cell_notes(SHEET).unwrap(), cols_deleted);
    book.undo().unwrap();

    let range = Range::parse_a1("A1:B3").unwrap();
    book.sort(SHEET, range, ColIdx::new(0).unwrap(), false)
        .unwrap();
    let sorted = [
        note("A1", Some("Alice"), "ten note", NoteKind::Note),
        note("A2", None, "twenty note", NoteKind::Note),
        note("B2", None, "", NoteKind::Threaded),
        note("A3", Some("Alice"), "thirty note", NoteKind::Note),
    ];
    assert_eq!(&*book.cell_notes(SHEET).unwrap(), sorted);
    book.undo().unwrap();
    assert_eq!(
        &*book.cell_notes(SHEET).unwrap(),
        expected_initial().as_slice()
    );
    book.redo().unwrap();
    assert_eq!(&*book.cell_notes(SHEET).unwrap(), sorted);
    book.undo().unwrap();
}

#[test]
fn cell_notes_follow_row_column_sort_undo_and_redo_on_both_readers() {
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
fn the_notes_of_a_hidden_row_stay_in_a_sort() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("hidden.xlsx");
    write_xlsx_with_notes(
        &path,
        SAMPLE_COMMENTS,
        &vml_drawing(&["A1", "A2", "A3", "B3"]),
        Some(SAMPLE_THREADED),
    );
    let mut book = open_xlsx_with(&path, XlsxReader::Fast).unwrap().workbook;
    book.set_rows_hidden(SHEET, Range::parse_a1("A3").unwrap(), true)
        .unwrap();
    let initial = book.cell_notes(SHEET).unwrap().to_vec();
    let range = Range::parse_a1("A1:B3").unwrap();
    book.sort(SHEET, range, ColIdx::new(0).unwrap(), false)
        .unwrap();
    let sorted = [
        note("A1", Some("Alice"), "ten note", NoteKind::Note),
        note("A2", Some("Alice"), "thirty note", NoteKind::Note),
        note("A3", None, "twenty note", NoteKind::Note),
        note("B3", None, "", NoteKind::Threaded),
    ];
    assert_eq!(&*book.cell_notes(SHEET).unwrap(), sorted);
    book.undo().unwrap();
    assert_eq!(&*book.cell_notes(SHEET).unwrap(), initial.as_slice());
    book.redo().unwrap();
    assert_eq!(&*book.cell_notes(SHEET).unwrap(), sorted);
}

#[test]
fn cell_notes_follow_remove_duplicates_undo_and_redo_on_both_readers() {
    let comments = concat!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#,
        r#"<comments xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">"#,
        r#"<authors><author>Alice</author></authors><commentList>"#,
        r#"<comment ref="A1" authorId="0"><text><t>Alice:&#10;thirty</t></text></comment>"#,
        r#"<comment ref="A2" authorId="0"><text><t>first ten</t></text></comment>"#,
        r#"<comment ref="A3" authorId="0"><text><t>duplicate ten</t></text></comment>"#,
        r#"<comment ref="A4" authorId="0"><text><t>twenty</t></text></comment>"#,
        r#"</commentList></comments>"#,
    );
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("dedupe.xlsx");
    write_xlsx_with(
        &path,
        comments,
        &vml_drawing(&["A1", "A2", "A3", "A4"]),
        None,
        &FixtureOptions {
            duplicate_row: true,
            ..FixtureOptions::default()
        },
    );
    let initial = [
        note("A1", Some("Alice"), "thirty", NoteKind::Note),
        note("A2", None, "first ten", NoteKind::Note),
        note("A3", None, "duplicate ten", NoteKind::Note),
        note("A4", None, "twenty", NoteKind::Note),
    ];
    let deduped = [
        note("A1", Some("Alice"), "thirty", NoteKind::Note),
        note("A2", None, "first ten", NoteKind::Note),
        note("A3", None, "twenty", NoteKind::Note),
    ];
    for reader in [XlsxReader::Fast, XlsxReader::IronCalc] {
        let mut book = open_xlsx_with(&path, reader).unwrap().workbook;
        assert_eq!(&*book.cell_notes(SHEET).unwrap(), initial);
        let removed = book
            .remove_duplicate_rows(
                SHEET,
                Range::parse_a1("A1:B4").unwrap(),
                HeaderRow::Absent,
                &[ColIdx::new(0).unwrap()],
            )
            .unwrap();
        assert_eq!(removed.removed, 1);
        assert_eq!(&*book.cell_notes(SHEET).unwrap(), deduped);
        book.undo().unwrap();
        assert_eq!(&*book.cell_notes(SHEET).unwrap(), initial);
        book.redo().unwrap();
        assert_eq!(&*book.cell_notes(SHEET).unwrap(), deduped);
    }
}

#[test]
fn edits_on_another_sheet_and_sheet_delete_preserve_notes_on_both_readers() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("two_sheets.xlsx");
    write_xlsx_with(
        &path,
        SAMPLE_COMMENTS,
        &vml_drawing(&["A1", "A2", "A3", "B3"]),
        Some(SAMPLE_THREADED),
        &FixtureOptions {
            second_sheet: true,
            ..FixtureOptions::default()
        },
    );
    for reader in [XlsxReader::Fast, XlsxReader::IronCalc] {
        let mut book = open_xlsx_with(&path, reader).unwrap().workbook;
        assert_eq!(
            &*book.cell_notes(SHEET).unwrap(),
            expected_initial().as_slice()
        );
        book.set_input(SECOND, at("B2"), "changed").unwrap();
        assert_eq!(
            &*book.cell_notes(SHEET).unwrap(),
            expected_initial().as_slice()
        );
        book.insert_rows(SECOND, RowIdx::new(0).unwrap(), 1)
            .unwrap();
        assert_eq!(
            &*book.cell_notes(SHEET).unwrap(),
            expected_initial().as_slice(),
            "{reader:?}"
        );
        book.delete_columns(SECOND, ColIdx::new(0).unwrap(), 1)
            .unwrap();
        assert_eq!(
            &*book.cell_notes(SHEET).unwrap(),
            expected_initial().as_slice(),
            "{reader:?}"
        );
        book.delete_sheet(SHEET).unwrap();
        assert!(book.cell_notes(SHEET).unwrap().is_empty());
        book.undo().unwrap();
        assert_eq!(
            &*book.cell_notes(SHEET).unwrap(),
            expected_initial().as_slice(),
            "{reader:?}"
        );
        book.redo().unwrap();
        assert!(book.cell_notes(SHEET).unwrap().is_empty());
        book.undo().unwrap();
        assert_eq!(
            &*book.cell_notes(SHEET).unwrap(),
            expected_initial().as_slice(),
            "{reader:?}"
        );
    }
}

#[test]
fn notes_beside_a_drawing_or_table_keep_moving_on_standard_reader_and_drop_with_drawing_on_fast() {
    let dir = tempfile::tempdir().unwrap();
    let drawing_path = dir.path().join("with_drawing.xlsx");
    write_xlsx_with(
        &drawing_path,
        SAMPLE_COMMENTS,
        &vml_drawing(&["A1", "A2", "A3", "B3"]),
        Some(SAMPLE_THREADED),
        &FixtureOptions {
            with_drawing: true,
            ..FixtureOptions::default()
        },
    );
    let table_path = dir.path().join("with_table.xlsx");
    write_xlsx_with(
        &table_path,
        SAMPLE_COMMENTS,
        &vml_drawing(&["A1", "A2", "A3", "B3"]),
        Some(SAMPLE_THREADED),
        &FixtureOptions {
            with_table: true,
            ..FixtureOptions::default()
        },
    );

    let after_one = [
        note("A2", Some("Alice"), "thirty note", NoteKind::Note),
        note("A3", Some("Alice"), "ten note", NoteKind::Note),
        note("A4", None, "twenty note", NoteKind::Note),
        note("B4", None, "", NoteKind::Threaded),
    ];
    let after_two = [
        note("A3", Some("Alice"), "thirty note", NoteKind::Note),
        note("A4", Some("Alice"), "ten note", NoteKind::Note),
        note("A5", None, "twenty note", NoteKind::Note),
        note("B5", None, "", NoteKind::Threaded),
    ];
    for path in [&drawing_path, &table_path] {
        let mut standard = open_xlsx_with(path, XlsxReader::IronCalc).unwrap().workbook;
        standard
            .insert_rows(SHEET, RowIdx::new(0).unwrap(), 1)
            .unwrap();
        assert_eq!(&*standard.cell_notes(SHEET).unwrap(), after_one);
        standard
            .insert_rows(SHEET, RowIdx::new(0).unwrap(), 1)
            .unwrap();
        assert_eq!(&*standard.cell_notes(SHEET).unwrap(), after_two);
        standard.undo().unwrap();
        assert_eq!(&*standard.cell_notes(SHEET).unwrap(), after_one);
        standard.redo().unwrap();
        assert_eq!(&*standard.cell_notes(SHEET).unwrap(), after_two);
        standard.undo().unwrap();
        standard.undo().unwrap();
        assert_eq!(
            &*standard.cell_notes(SHEET).unwrap(),
            expected_initial().as_slice()
        );
    }

    let mut fast = open_xlsx_with(&drawing_path, XlsxReader::Fast)
        .unwrap()
        .workbook;
    assert_eq!(
        &*fast.cell_notes(SHEET).unwrap(),
        expected_initial().as_slice()
    );
    fast.insert_rows(SHEET, RowIdx::new(0).unwrap(), 1).unwrap();
    assert!(fast.cell_notes(SHEET).unwrap().is_empty());
    fast.undo().unwrap();
    assert_eq!(
        &*fast.cell_notes(SHEET).unwrap(),
        expected_initial().as_slice()
    );
}

#[test]
fn standard_reader_save_reports_match_with_and_without_shown_notes() {
    let dir = tempfile::tempdir().unwrap();
    let readable_path = dir.path().join("readable.xlsx");
    let unreadable_path = dir.path().join("unreadable.xlsx");
    let broken_vml = vml_drawing(&["A1", "A2", "A3", "B3"]).replace("</xml>", "<v:rect/></xml>");
    let options = FixtureOptions {
        with_drawing: true,
        ..FixtureOptions::default()
    };
    write_xlsx_with(
        &readable_path,
        SAMPLE_COMMENTS,
        &vml_drawing(&["A1", "A2", "A3", "B3"]),
        Some(SAMPLE_THREADED),
        &options,
    );
    write_xlsx_with(
        &unreadable_path,
        SAMPLE_COMMENTS,
        &broken_vml,
        Some(SAMPLE_THREADED),
        &options,
    );

    let save_reports = |source: &Path, saved: &Path| {
        let mut book = open_xlsx_with(source, XlsxReader::IronCalc)
            .unwrap()
            .workbook;
        let first = book.save_snapshot(saved, SaveTarget::Document).unwrap();
        let first_report = (first.dropped().to_vec(), first.kept().to_vec());
        save_xlsx(first).unwrap();

        let range = Range::parse_a1("A1:B3").unwrap();
        book.sort(SHEET, range, ColIdx::new(0).unwrap(), false)
            .unwrap();
        book.undo().unwrap();
        let after_sort_undo = book.save_snapshot(saved, SaveTarget::Document).unwrap();
        let sort_report = (
            after_sort_undo.dropped().to_vec(),
            after_sort_undo.kept().to_vec(),
        );
        save_xlsx(after_sort_undo).unwrap();

        book.insert_rows(SHEET, RowIdx::new(0).unwrap(), 1).unwrap();
        book.undo().unwrap();
        let after_insert_undo = book.save_snapshot(saved, SaveTarget::Document).unwrap();
        let insert_report = (
            after_insert_undo.dropped().to_vec(),
            after_insert_undo.kept().to_vec(),
        );
        (first_report, sort_report, insert_report)
    };

    let with_shown = save_reports(&readable_path, &dir.path().join("saved_with.xlsx"));
    let without_shown = save_reports(&unreadable_path, &dir.path().join("saved_without.xlsx"));
    assert!(with_shown.0.0.contains(&Unsupported::Comments));
    assert!(!with_shown.1.0.contains(&Unsupported::Comments));
    assert!(!with_shown.2.0.contains(&Unsupported::Comments));
    assert_eq!(with_shown, without_shown);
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
fn a_sheet_with_only_a_comment_of_excel_365_tells_a_csv_save_that_it_has_notes() {
    const ONLY_THREADED: &str = concat!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#,
        r#"<comments xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">"#,
        r#"<authors><author>tc</author></authors><commentList>"#,
        r#"<comment ref="B3" authorId="0"><text><t>[Threaded comment]&#10;placeholder</t></text></comment>"#,
        r#"</commentList></comments>"#,
    );
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("threaded.xlsx");
    write_xlsx_with_notes(
        &path,
        ONLY_THREADED,
        &vml_drawing(&["B3"]),
        Some(SAMPLE_THREADED),
    );
    for reader in [XlsxReader::Fast, XlsxReader::IronCalc] {
        let book = open_xlsx_with(&path, reader).unwrap().workbook;
        assert_eq!(
            &*book.cell_notes(SHEET).unwrap(),
            [note("B3", None, "", NoteKind::Threaded)]
        );
        assert!(book.file_cells(SHEET, 0).unwrap().has_notes);
    }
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

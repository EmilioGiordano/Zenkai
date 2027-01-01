use std::io::{Cursor, Read, Write};
use std::time::Duration;

use gpui_kit::{Pixels, Point, TestAppContext, point, px};
use rust_xlsxwriter::Formula;
use zenkai_engine::{Engine, Workbook};
use zenkai_i18n::t;
use zenkai_types::{CellPos, Range};
use zip::write::SimpleFileOptions;

use super::Severity;
use super::harness::Harness;
use crate::actions;

fn pos(a1: &str) -> CellPos {
    CellPos::parse_a1(a1).unwrap()
}

fn vml_shape(id: u32, a1: &str) -> String {
    let at = pos(a1);
    format!(
        concat!(
            r##"<v:shape id="_x0000_s{}" type="#_x0000_t202" style='width:300pt'>"##,
            r#"<v:textbox><div style='text-align:left'></div></v:textbox>"#,
            r#"<x:ClientData ObjectType="Note"><x:Anchor>1, 2, 3, 4, 5, 6, 7, 8</x:Anchor>"#,
            r#"<x:Row>{}</x:Row><x:Column>{}</x:Column></x:ClientData></v:shape>"#,
        ),
        id,
        at.row.get(),
        at.col.get()
    )
}

fn noted_workbook() -> Workbook {
    let mut source = rust_xlsxwriter::Workbook::new();
    let sheet = source.add_worksheet();
    sheet.write_number(0, 0, 10.0).unwrap();
    sheet
        .write_formula(1, 1, Formula::new("=A1*2").set_result("20"))
        .unwrap();
    sheet.write_string(1, 2, "plain").unwrap();
    let base = source.save_to_buffer().unwrap();

    let comments = concat!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#,
        r#"<comments xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">"#,
        r#"<authors><author>Alice</author></authors><commentList>"#,
        r#"<comment ref="B2" authorId="0"><text><t>Alice:&#10;Check total</t></text></comment>"#,
        r#"<comment ref="C2" authorId="0"><text><t>Plain note</t></text></comment>"#,
        r#"<comment ref="G2" authorId="0"><text><t>Inner note</t></text></comment>"#,
        r#"</commentList></comments>"#,
    );
    let shapes: String = ["B2", "C2", "G2"]
        .iter()
        .enumerate()
        .map(|(index, a1)| vml_shape(1025 + index as u32, a1))
        .collect();
    let vml = format!(
        concat!(
            r#"<xml xmlns:v="urn:schemas-microsoft-com:vml" "#,
            r#"xmlns:o="urn:schemas-microsoft-com:office:office" "#,
            r#"xmlns:x="urn:schemas-microsoft-com:office:excel">"#,
            r#"<o:shapelayout v:ext="edit"><o:idmap v:ext="edit" data="1"/></o:shapelayout>"#,
            r#"<v:shapetype id="_x0000_t202"/>{}</xml>"#,
        ),
        shapes
    );

    let mut archive = zip::ZipArchive::new(Cursor::new(base)).unwrap();
    let mut out = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let options = SimpleFileOptions::default();
    for index in 0..archive.len() {
        let mut entry = archive.by_index(index).unwrap();
        let name = entry.name().unwrap().to_string();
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
                "</sheetData>",
                r#"</sheetData><mergeCells count="1"><mergeCell ref="F1:G2"/></mergeCells>"#,
                1,
            );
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
    let rels = concat!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#,
        r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">"#,
        r#"<Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/vmlDrawing" Target="../drawings/vmlDrawing1.vml"/>"#,
        r#"<Relationship Id="rId2" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/comments" Target="../comments1.xml"/>"#,
        r#"</Relationships>"#,
    );
    out.start_file("xl/worksheets/_rels/sheet1.xml.rels", options)
        .unwrap();
    out.write_all(rels.as_bytes()).unwrap();
    out.start_file("xl/comments1.xml", options).unwrap();
    out.write_all(comments.as_bytes()).unwrap();
    out.start_file("xl/drawings/vmlDrawing1.vml", options)
        .unwrap();
    out.write_all(vml.as_bytes()).unwrap();

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("notes.xlsx");
    std::fs::write(&path, out.finish().unwrap().into_inner()).unwrap();
    zenkai_engine::open_xlsx(&path).unwrap().workbook
}

fn cell_center(app: &mut Harness<'_>, a1: &str) -> Point<Pixels> {
    let grid_bounds = app.drawn_bounds("grid").expect("grid is drawn");
    let (x0, y0, x1, y1) = app.update(|workspace, cx| {
        workspace
            .grid
            .read(cx)
            .note_cell_rect(pos(a1))
            .expect("cell is visible")
    });
    point(
        grid_bounds.origin.x + px((x0 + x1) / 2.0),
        grid_bounds.origin.y + px((y0 + y1) / 2.0),
    )
}

fn marquee(app: &mut Harness<'_>) -> Vec<Range> {
    app.update(|workspace, cx| workspace.grid.read(cx).marquee().to_vec())
}

fn active_description(app: &mut Harness<'_>) -> String {
    app.update(|workspace, cx| workspace.grid.read(cx).active_description().to_string())
}

#[gpui_kit::test]
fn note_card_shows_after_the_hover_delay(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, noted_workbook());
    let b2 = cell_center(&mut app, "B2");
    app.move_mouse_to(b2);
    app.advance(Duration::from_millis(200));
    assert!(app.drawn_bounds("note-card").is_none());

    app.advance(Duration::from_millis(150));
    assert!(app.drawn_bounds("note-card").is_some());

    // Hovering the first cell of a merged area also opens a note placed on an inner cell.
    let f1 = cell_center(&mut app, "F1");
    app.move_mouse_to(f1);
    app.advance(Duration::from_millis(500));
    assert!(app.drawn_bounds("note-card").is_some());
}

#[gpui_kit::test]
fn escape_hides_only_the_card_and_the_next_escape_does_its_usual_work(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, noted_workbook());
    app.select("A1");
    app.dispatch(actions::Copy);
    assert!(!marquee(&mut app).is_empty());

    let b2 = cell_center(&mut app, "B2");
    app.move_mouse_to(b2);
    app.advance(Duration::from_millis(350));
    assert!(app.drawn_bounds("note-card").is_some());

    app.press("escape");
    assert!(app.drawn_bounds("note-card").is_none());
    assert!(!marquee(&mut app).is_empty());

    app.press("escape");
    assert!(marquee(&mut app).is_empty());
}

#[gpui_kit::test]
fn escape_during_the_hover_delay_does_its_usual_work_and_the_note_shows_when_the_pointer_moves(
    cx: &mut TestAppContext,
) {
    let mut app = Harness::open(cx, noted_workbook());
    app.select("A1");
    app.dispatch(actions::Copy);
    assert!(!marquee(&mut app).is_empty());

    let b2 = cell_center(&mut app, "B2");
    app.move_mouse_to(b2);
    app.advance(Duration::from_millis(150));
    assert!(app.drawn_bounds("note-card").is_none());

    app.press("escape");
    assert!(marquee(&mut app).is_empty());

    // After a key the pointer counts as gone until it moves again.
    app.move_mouse_to(b2 + point(px(1.0), px(0.0)));
    app.advance(Duration::from_millis(350));
    assert!(app.drawn_bounds("note-card").is_some());
}

#[gpui_kit::test]
fn clicking_the_note_card_selects_the_cell_under_it(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, noted_workbook());
    app.select("A1");
    let b2 = cell_center(&mut app, "B2");
    app.move_mouse_to(b2);
    app.advance(Duration::from_millis(350));

    let card = app.drawn_bounds("note-card").expect("note card is drawn");
    let under = app
        .update(|workspace, cx| workspace.grid.read(cx).cell_at(card.center()))
        .expect("note card sits over a cell");
    assert_ne!(under, pos("B2"));

    app.click_at(card.center());
    assert!(app.drawn_bounds("note-card").is_none());
    let active = app.update(|workspace, cx| workspace.grid.read(cx).selection().active);
    assert_eq!(active, under);
}

#[gpui_kit::test]
fn typing_hides_the_note_card(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, noted_workbook());
    app.select("A1");
    let b2 = cell_center(&mut app, "B2");
    app.move_mouse_to(b2);
    app.advance(Duration::from_millis(350));
    assert!(app.drawn_bounds("note-card").is_some());

    app.type_text("z");
    assert!(app.drawn_bounds("note-card").is_none());
    assert!(app.update(|workspace, cx| workspace.grid.read(cx).editor().is_some()));
}

#[gpui_kit::test]
fn active_cell_description_includes_its_note_and_merged_inner_notes(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, noted_workbook());
    app.select("A1");
    assert_eq!(active_description(&mut app), "");

    app.select("B2");
    assert_eq!(
        active_description(&mut app),
        "=A1*2, Note by Alice: Check total"
    );

    app.select("C2");
    assert_eq!(active_description(&mut app), "Note: Plain note");

    app.select("F1");
    assert_eq!(active_description(&mut app), "Note: Inner note");
}

fn noted_workbook_with_thread() -> Workbook {
    let mut source = rust_xlsxwriter::Workbook::new();
    let sheet = source.add_worksheet();
    sheet.write_number(0, 0, 10.0).unwrap();
    sheet.write_number(1, 1, 20.0).unwrap();
    sheet.write_string(1, 2, "plain").unwrap();
    sheet.write_string(1, 3, "threaded").unwrap();
    let base = source.save_to_buffer().unwrap();

    let comments = concat!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#,
        r#"<comments xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">"#,
        r#"<authors><author>Alice</author><author>tc</author></authors><commentList>"#,
        r#"<comment ref="B2" authorId="0"><text><t>Alice:&#10;Check total</t></text></comment>"#,
        r#"<comment ref="C2" authorId="0"><text><t>Plain note</t></text></comment>"#,
        r#"<comment ref="D2" authorId="1"><text><t>[Threaded comment]&#10;placeholder</t></text></comment>"#,
        r#"<comment ref="G2" authorId="0"><text><t>Inner note</t></text></comment>"#,
        r#"</commentList></comments>"#,
    );
    let threaded = concat!(
        r#"<ThreadedComments xmlns="http://schemas.microsoft.com/office/spreadsheetml/2018/threadedcomments">"#,
        r#"<threadedComment ref="D2" id="{AA}"><text>reply</text></threadedComment>"#,
        r#"</ThreadedComments>"#,
    );
    let shapes: String = ["B2", "C2", "D2", "G2"]
        .iter()
        .enumerate()
        .map(|(index, a1)| vml_shape(1025 + index as u32, a1))
        .collect();
    let vml = format!(
        concat!(
            r#"<xml xmlns:v="urn:schemas-microsoft-com:vml" "#,
            r#"xmlns:o="urn:schemas-microsoft-com:office:office" "#,
            r#"xmlns:x="urn:schemas-microsoft-com:office:excel">"#,
            r#"<o:shapelayout v:ext="edit"><o:idmap v:ext="edit" data="1"/></o:shapelayout>"#,
            r#"<v:shapetype id="_x0000_t202"/>{}</xml>"#,
        ),
        shapes
    );

    let mut archive = zip::ZipArchive::new(Cursor::new(base)).unwrap();
    let mut out = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let options = SimpleFileOptions::default();
    for index in 0..archive.len() {
        let mut entry = archive.by_index(index).unwrap();
        let name = entry.name().unwrap().into_owned();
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
                "</sheetData>",
                r#"</sheetData><mergeCells count="1"><mergeCell ref="F1:G2"/></mergeCells>"#,
                1,
            );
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
    let rels = concat!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#,
        r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">"#,
        r#"<Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/vmlDrawing" Target="../drawings/vmlDrawing1.vml"/>"#,
        r#"<Relationship Id="rId2" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/comments" Target="../comments1.xml"/>"#,
        r#"<Relationship Id="rId3" Type="http://schemas.microsoft.com/office/2017/10/relationships/threadedComment" Target="../threadedComments/threadedComment1.xml"/>"#,
        r#"</Relationships>"#,
    );
    out.start_file("xl/worksheets/_rels/sheet1.xml.rels", options)
        .unwrap();
    out.write_all(rels.as_bytes()).unwrap();
    out.start_file("xl/comments1.xml", options).unwrap();
    out.write_all(comments.as_bytes()).unwrap();
    out.start_file("xl/drawings/vmlDrawing1.vml", options)
        .unwrap();
    out.write_all(vml.as_bytes()).unwrap();
    out.start_file("xl/threadedComments/threadedComment1.xml", options)
        .unwrap();
    out.write_all(threaded.as_bytes()).unwrap();

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("notes-with-thread.xlsx");
    std::fs::write(&path, out.finish().unwrap().into_inner()).unwrap();
    zenkai_engine::open_xlsx(&path).unwrap().workbook
}

fn note_cells(app: &mut Harness<'_>) -> Vec<CellPos> {
    app.with_workbook(|workbook, sheet| {
        workbook
            .cell_notes(sheet)
            .unwrap()
            .iter()
            .map(|note| note.at)
            .collect()
    })
}

fn is_dirty(app: &mut Harness<'_>) -> bool {
    app.update(|workspace, _| workspace.documents.active().is_some_and(|doc| doc.dirty))
}

fn shows_delete_note(app: &mut Harness<'_>) -> bool {
    app.update(|workspace, cx| workspace.selection_has_deletable_note(cx))
}

#[gpui_kit::test]
fn delete_note_action_updates_engine_marks_card_and_status_with_undo_and_redo(
    cx: &mut TestAppContext,
) {
    let mut app = Harness::open(cx, noted_workbook_with_thread());
    assert!(!is_dirty(&mut app));

    app.select("A1");
    assert!(!shows_delete_note(&mut app));
    app.dispatch(actions::DeleteNote);
    assert_eq!(
        app.notice_texts().first().map(String::as_str),
        Some(t!("note.none_here"))
    );
    assert!(!is_dirty(&mut app));
    assert_eq!(app.with_workbook(|wb, _| wb.undo_depth()), 0);

    app.select("D2");
    assert!(!shows_delete_note(&mut app));
    app.dispatch(actions::DeleteNote);
    assert_eq!(
        app.notice_texts().first().map(String::as_str),
        Some(t!("note.threads_kept", count = 1).as_str())
    );
    assert!(!is_dirty(&mut app));
    assert_eq!(
        note_cells(&mut app),
        vec![pos("B2"), pos("C2"), pos("D2"), pos("G2")]
    );

    app.select("B2");
    assert!(shows_delete_note(&mut app));
    let b2 = cell_center(&mut app, "B2");
    app.move_mouse_to(b2);
    app.advance(Duration::from_millis(350));
    assert!(app.drawn_bounds("note-card").is_some());

    app.dispatch(actions::DeleteNote);
    assert!(is_dirty(&mut app));
    assert_eq!(
        app.notice_texts().first().map(String::as_str),
        Some(t!("note.deleted", count = 1, cell = pos("B2")).as_str())
    );
    assert_eq!(note_cells(&mut app), vec![pos("C2"), pos("D2"), pos("G2")]);
    assert!(app.drawn_bounds("note-card").is_none());
    assert_eq!(active_description(&mut app), "");

    app.undo();
    assert_eq!(
        note_cells(&mut app),
        vec![pos("B2"), pos("C2"), pos("D2"), pos("G2")]
    );
    assert_eq!(active_description(&mut app), "Note by Alice: Check total");

    app.dispatch(actions::Redo);
    assert_eq!(note_cells(&mut app), vec![pos("C2"), pos("D2"), pos("G2")]);
    assert_eq!(active_description(&mut app), "");

    app.select_areas(&["C2", "F1", "D2"]);
    assert!(shows_delete_note(&mut app));
    app.dispatch(actions::DeleteNote);
    assert_eq!(note_cells(&mut app), vec![pos("D2")]);
    assert_eq!(
        app.notice_texts().first().map(String::as_str),
        Some(
            format!(
                "{}. {}",
                t!("note.deleted", count = 2),
                t!("note.threads_kept", count = 1)
            )
            .as_str()
        )
    );
    app.undo();
    assert_eq!(note_cells(&mut app), vec![pos("C2"), pos("D2"), pos("G2")]);
}

#[gpui_kit::test]
fn delete_note_is_refused_on_a_read_only_workbook(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, noted_workbook_with_thread());
    app.update(|workspace, _| {
        if let Some(document) = workspace.documents.active_mut() {
            document.read_only = true;
        }
    });

    app.select("B2");
    app.dispatch(actions::DeleteNote);
    let refused = t!("notice.read_only_refused");
    assert_eq!(
        app.notice_texts().first().map(String::as_str),
        Some(refused)
    );
    assert_eq!(app.notice_severity(refused), Some(Severity::Warning));
    assert_eq!(
        note_cells(&mut app),
        vec![pos("B2"), pos("C2"), pos("D2"), pos("G2")]
    );
}

#[gpui_kit::test]
fn clear_all_deletes_cell_and_note_in_one_undo_step(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, noted_workbook_with_thread());
    app.select("B2");
    app.dispatch(actions::ClearAll);
    assert_eq!(app.input("B2"), "");
    assert_eq!(note_cells(&mut app), vec![pos("C2"), pos("D2"), pos("G2")]);

    app.undo();
    assert_eq!(app.input("B2"), "20");
    assert_eq!(
        note_cells(&mut app),
        vec![pos("B2"), pos("C2"), pos("D2"), pos("G2")]
    );
}

fn unreadable_notes_workbook() -> Workbook {
    let mut source = rust_xlsxwriter::Workbook::new();
    let sheet = source.add_worksheet();
    sheet.write_number(0, 0, 10.0).unwrap();
    let base = source.save_to_buffer().unwrap();

    let vml = format!(
        concat!(
            r#"<xml xmlns:v="urn:schemas-microsoft-com:vml" "#,
            r#"xmlns:o="urn:schemas-microsoft-com:office:office" "#,
            r#"xmlns:x="urn:schemas-microsoft-com:office:excel">"#,
            r#"<o:shapelayout v:ext="edit"><o:idmap v:ext="edit" data="1"/></o:shapelayout>"#,
            r#"<v:shapetype id="_x0000_t202"/>{}</xml>"#,
        ),
        vml_shape(1025, "A1")
    );

    let mut archive = zip::ZipArchive::new(Cursor::new(base)).unwrap();
    let mut out = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let options = SimpleFileOptions::default();
    for index in 0..archive.len() {
        let mut entry = archive.by_index(index).unwrap();
        let name = entry.name().unwrap().into_owned();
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
    let rels = concat!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#,
        r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">"#,
        r#"<Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/vmlDrawing" Target="../drawings/vmlDrawing1.vml"/>"#,
        r#"<Relationship Id="rId2" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/comments" Target="../comments1.xml"/>"#,
        r#"</Relationships>"#,
    );
    out.start_file("xl/worksheets/_rels/sheet1.xml.rels", options)
        .unwrap();
    out.write_all(rels.as_bytes()).unwrap();
    out.start_file("xl/comments1.xml", options).unwrap();
    out.write_all(b"<comments><commentList><comment ref=\"A1\"><text><t>broken")
        .unwrap();
    out.start_file("xl/drawings/vmlDrawing1.vml", options)
        .unwrap();
    out.write_all(vml.as_bytes()).unwrap();

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("unreadable-notes.xlsx");
    std::fs::write(&path, out.finish().unwrap().into_inner()).unwrap();
    zenkai_engine::open_xlsx(&path).unwrap().workbook
}

#[gpui_kit::test]
fn delete_note_on_unreadable_notes_shows_notice_and_leaves_document_unmodified(
    cx: &mut TestAppContext,
) {
    let mut app = Harness::open(cx, unreadable_notes_workbook());
    assert!(!is_dirty(&mut app));

    app.select("A1");
    app.dispatch(actions::DeleteNote);
    assert_eq!(
        app.notice_texts().first().map(String::as_str),
        Some(t!("note.unreadable"))
    );
    assert!(!is_dirty(&mut app));
    assert_eq!(app.with_workbook(|wb, _| wb.undo_depth()), 0);
}

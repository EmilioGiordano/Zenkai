use std::io::{Cursor, Read, Write};
use std::time::Duration;

use gpui_kit::{Focusable as _, Pixels, Point, TestAppContext, point, px};
use rust_xlsxwriter::Formula;
use zenkai_engine::{Engine, Workbook};
use zenkai_i18n::t;
use zenkai_types::{CellPos, ColIdx, Range, RowIdx, SheetId};
use zip::write::SimpleFileOptions;

use super::Severity;
use super::harness::Harness;
use super::note_card::ShownCardContent;
use crate::actions;
use crate::selection_menu::NoteEntry;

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

// A shape that is no note in the drawing of the notes: Zenkai leaves all of them as they are.
fn unreadable_notes_workbook() -> Workbook {
    let mut source = rust_xlsxwriter::Workbook::new();
    let sheet = source.add_worksheet();
    sheet.write_number(0, 0, 10.0).unwrap();
    sheet
        .insert_note(0, 0, &rust_xlsxwriter::Note::new("kept"))
        .unwrap();
    let base = source.save_to_buffer().unwrap();

    let mut archive = zip::ZipArchive::new(Cursor::new(base)).unwrap();
    let mut out = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let options = SimpleFileOptions::default();
    let mut changed = false;
    for index in 0..archive.len() {
        let mut entry = archive.by_index(index).unwrap();
        let name = entry.name().unwrap().into_owned();
        let mut body = Vec::new();
        entry.read_to_end(&mut body).unwrap();
        if name.ends_with(".vml") {
            let vml = String::from_utf8(body).unwrap();
            body = vml.replace("</xml>", "<v:rect/></xml>").into_bytes();
            changed = true;
        }
        out.start_file(name, options).unwrap();
        out.write_all(&body).unwrap();
    }
    assert!(changed);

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

#[gpui_kit::test]
fn a_new_note_on_unreadable_notes_is_refused_before_anything_is_typed(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, unreadable_notes_workbook());

    app.select("A1");
    app.press("shift-f2");
    assert!(app.update(|ws, _| ws.note_editor.is_none()));
    assert_eq!(
        app.notice_texts().first().map(String::as_str),
        Some(t!("note.unreadable"))
    );
    assert!(!is_dirty(&mut app));
}

fn threaded_cases_workbook() -> Workbook {
    let mut source = rust_xlsxwriter::Workbook::new();
    let sheet = source.add_worksheet();
    sheet.write_string(1, 1, "three").unwrap();
    sheet.write_string(1, 2, "many").unwrap();
    sheet.write_string(1, 3, "long-names").unwrap();
    let base = source.save_to_buffer().unwrap();

    let comments = concat!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#,
        r#"<comments xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">"#,
        r#"<authors><author>tc</author></authors><commentList>"#,
        r#"<comment ref="B2" authorId="0"><text><t>placeholder</t></text></comment>"#,
        r#"<comment ref="C2" authorId="0"><text><t>placeholder</t></text></comment>"#,
        r#"<comment ref="D2" authorId="0"><text><t>placeholder</t></text></comment>"#,
        r#"</commentList></comments>"#,
    );
    let long_name = "Alexandria ".repeat(25);
    let persons = format!(
        concat!(
            r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#,
            r#"<personList xmlns="http://schemas.microsoft.com/office/spreadsheetml/2018/threadedcomments">"#,
            r#"<person displayName="Ann" id="{{ANN}}"/>"#,
            r#"<person displayName="Bob" id="{{BOB}}"/>"#,
            r#"<person displayName="{long_name}" id="{{LONG}}"/>"#,
            r#"</personList>"#,
        ),
        long_name = long_name
    );

    let mut threaded = String::from(
        r#"<ThreadedComments xmlns="http://schemas.microsoft.com/office/spreadsheetml/2018/threadedcomments">"#,
    );
    // B2: 3 comments, including one unknown author.
    threaded.push_str(concat!(
        r#"<threadedComment ref="B2" dT="2026-01-01T10:00:00.00" personId="{ann}" id="{B1}"><text>Check total</text></threadedComment>"#,
        r#"<threadedComment ref="B2" dT="2026-01-01T11:00:00.00" personId="{unknown}" id="{B2}" parentId="{B1}"><text>Following up</text></threadedComment>"#,
        r#"<threadedComment ref="B2" dT="2026-01-01T12:00:00.00" personId="{bob}" id="{B3}" parentId="{B1}"><text>Looks good</text></threadedComment>"#,
    ));
    // C2: 105 comments (past the 100-comment card cap).
    threaded.push_str(
        r#"<threadedComment ref="C2" dT="2026-01-01T00:00:00.00" personId="{ann}" id="{C0}"><text>Comment 0</text></threadedComment>"#,
    );
    for index in 1..105 {
        threaded.push_str(&format!(
            r#"<threadedComment ref="C2" dT="2026-01-01T00:{:02}:{:02}.00" personId="{{bob}}" id="{{C{index}}}" parentId="{{C0}}"><text>Reply {index}</text></threadedComment>"#,
            index / 60,
            index % 60
        ));
    }
    // D2: long author names.
    threaded.push_str(concat!(
        r#"<threadedComment ref="D2" dT="2026-01-01T10:00:00.00" personId="{long}" id="{D1}"><text>First note</text></threadedComment>"#,
        r#"<threadedComment ref="D2" dT="2026-01-01T11:00:00.00" personId="{long}" id="{D2}" parentId="{D1}"><text>Second note</text></threadedComment>"#,
    ));
    threaded.push_str("</ThreadedComments>");

    let shapes: String = ["B2", "C2", "D2"]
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
        if name.eq_ignore_ascii_case("xl/_rels/workbook.xml.rels") {
            let xml = String::from_utf8(body).unwrap().replacen(
                "</Relationships>",
                concat!(
                    r#"<Relationship Id="rId99" "#,
                    r#"Type="http://schemas.microsoft.com/office/2017/10/relationships/person" "#,
                    r#"Target="persons/person.xml"/></Relationships>"#,
                ),
                1,
            );
            body = xml.into_bytes();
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
    out.start_file("xl/persons/person.xml", options).unwrap();
    out.write_all(persons.as_bytes()).unwrap();

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("threaded-cases.xlsx");
    std::fs::write(&path, out.finish().unwrap().into_inner()).unwrap();
    zenkai_engine::open_xlsx(&path).unwrap().workbook
}

#[gpui_kit::test]
fn threaded_comment_card_draws_replies_caps_at_100_handles_long_names_and_matches_measured_height(
    cx: &mut TestAppContext,
) {
    let mut app = Harness::open(cx, threaded_cases_workbook());

    app.select("B2");
    assert_eq!(
        active_description(&mut app),
        "Comment: Ann: Check total; Unknown person: Following up; Bob: Looks good"
    );

    // Three comments: each block drawn, hint below body, no "more" line, measured == drawn height.
    let b2 = cell_center(&mut app, "B2");
    app.move_mouse_to(b2);
    app.advance(Duration::from_millis(350));
    let card = app.drawn_bounds("note-card").expect("thread card is drawn");
    let measured = app
        .update_in(|ws, window, cx| ws.shown_note_card_measured(window, cx))
        .expect("shown card is measured");
    assert_eq!(card.size.height, px(measured.height));
    assert!(app.drawn_bounds("note-card-comment-0").is_some());
    assert!(app.drawn_bounds("note-card-comment-1").is_some());
    assert!(app.drawn_bounds("note-card-comment-2").is_some());
    assert!(app.drawn_bounds("note-card-comment-3").is_none());
    assert!(app.drawn_bounds("note-card-thread-more").is_none());
    assert_eq!(
        app.update(|ws, _| ws.shown_note_card_content()),
        Some(ShownCardContent::Thread {
            comments: vec![
                ("Ann".to_string(), "Check total".to_string()),
                (
                    t!("note.thread_unknown_author").to_string(),
                    "Following up".to_string(),
                ),
                ("Bob".to_string(), "Looks good".to_string()),
            ],
            more: None,
            hint: t!("note.threaded").to_string(),
        })
    );
    let body = app.drawn_bounds("note-card-body").unwrap();
    let hint = app.drawn_bounds("note-card-hint").unwrap();
    assert!(body.bottom() <= hint.top());

    // Over 100 comments: capped at 100 blocks, shows "more" line above hint, measured == drawn.
    app.press("escape");
    let c2 = cell_center(&mut app, "C2");
    app.move_mouse_to(c2);
    app.advance(Duration::from_millis(350));
    let card = app
        .drawn_bounds("note-card")
        .expect("many-comment card is drawn");
    let measured = app
        .update_in(|ws, window, cx| ws.shown_note_card_measured(window, cx))
        .expect("many-comment card is measured");
    assert_eq!(card.size.height, px(measured.height));
    assert!(app.drawn_bounds("note-card-comment-99").is_some());
    assert!(app.drawn_bounds("note-card-comment-100").is_none());
    let expected_many: Vec<(String, String)> =
        std::iter::once(("Ann".to_string(), "Comment 0".to_string()))
            .chain((1..100).map(|index| ("Bob".to_string(), format!("Reply {index}"))))
            .collect();
    assert_eq!(
        app.update(|ws, _| ws.shown_note_card_content()),
        Some(ShownCardContent::Thread {
            comments: expected_many,
            more: Some(t!("note.thread_more", count = 5)),
            hint: t!("note.threaded").to_string(),
        })
    );
    let body = app.drawn_bounds("note-card-body").unwrap();
    let more = app
        .drawn_bounds("note-card-thread-more")
        .expect("more comments line is drawn");
    let hint = app
        .drawn_bounds("note-card-hint")
        .expect("read-only hint is drawn");
    assert!(body.bottom() <= more.top());
    assert!(more.bottom() <= hint.top());

    // Long names: width stays within MAX_WIDTH and measured == drawn height.
    app.press("escape");
    let d2 = cell_center(&mut app, "D2");
    app.move_mouse_to(d2);
    app.advance(Duration::from_millis(350));
    let card = app
        .drawn_bounds("note-card")
        .expect("long-name card is drawn");
    let measured = app
        .update_in(|ws, window, cx| ws.shown_note_card_measured(window, cx))
        .expect("long-name card is measured");
    assert!(card.size.width <= px(crate::note_card::MAX_WIDTH));
    assert_eq!(card.size.height, px(measured.height));
    assert!(app.drawn_bounds("note-card-comment-0").is_some());
    assert!(app.drawn_bounds("note-card-comment-1").is_some());
    assert!(app.drawn_bounds("note-card-thread-more").is_none());
    let expected_long: String = "Alexandria ".repeat(25).chars().take(255).collect();
    assert_eq!(
        app.update(|ws, _| ws.shown_note_card_content()),
        Some(ShownCardContent::Thread {
            comments: vec![
                (expected_long.clone(), "First note".to_string()),
                (expected_long, "Second note".to_string()),
            ],
            more: None,
            hint: t!("note.threaded").to_string(),
        })
    );
}

fn keyboard_thread_workbook() -> Workbook {
    let mut source = rust_xlsxwriter::Workbook::new();
    let sheet = source.add_worksheet();
    sheet.write_string(1, 1, "three").unwrap();
    sheet.write_string(1, 2, "tall").unwrap();
    sheet.write_string(1, 4, "plain").unwrap();
    sheet.write_string(79, 1, "far").unwrap();
    let second = source.add_worksheet();
    second.write_string(0, 0, "other").unwrap();
    let base = source.save_to_buffer().unwrap();

    let comments = concat!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#,
        r#"<comments xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">"#,
        r#"<authors><author>Alice</author><author>tc</author></authors><commentList>"#,
        r#"<comment ref="B2" authorId="1"><text><t>placeholder</t></text></comment>"#,
        r#"<comment ref="C2" authorId="1"><text><t>placeholder</t></text></comment>"#,
        r#"<comment ref="E2" authorId="0"><text><t>Plain note</t></text></comment>"#,
        r#"<comment ref="B80" authorId="1"><text><t>placeholder</t></text></comment>"#,
        r#"</commentList></comments>"#,
    );
    let persons = concat!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#,
        r#"<personList xmlns="http://schemas.microsoft.com/office/spreadsheetml/2018/threadedcomments">"#,
        r#"<person displayName="Ann" id="{ANN}"/>"#,
        r#"<person displayName="Bob" id="{BOB}"/>"#,
        r#"</personList>"#,
    );

    let mut threaded = String::from(
        r#"<ThreadedComments xmlns="http://schemas.microsoft.com/office/spreadsheetml/2018/threadedcomments">"#,
    );
    threaded.push_str(concat!(
        r#"<threadedComment ref="B2" dT="2026-01-01T10:00:00.00" personId="{ann}" id="{B1}"><text>Check total</text></threadedComment>"#,
        r#"<threadedComment ref="B2" dT="2026-01-01T11:00:00.00" personId="{unknown}" id="{B2}" parentId="{B1}"><text>Following up</text></threadedComment>"#,
        r#"<threadedComment ref="B2" dT="2026-01-01T12:00:00.00" personId="{bob}" id="{B3}" parentId="{B1}"><text>Looks good</text></threadedComment>"#,
    ));
    threaded.push_str(
        r#"<threadedComment ref="C2" dT="2026-01-01T00:00:00.00" personId="{ann}" id="{C0}"><text>Opening comment</text></threadedComment>"#,
    );
    for index in 1..40 {
        threaded.push_str(&format!(
            r#"<threadedComment ref="C2" dT="2026-01-01T00:{:02}:{:02}.00" personId="{{bob}}" id="{{C{index}}}" parentId="{{C0}}"><text>Reply line {index}</text></threadedComment>"#,
            index / 60,
            index % 60
        ));
    }
    threaded.push_str(
        r#"<threadedComment ref="B80" dT="2026-01-01T10:00:00.00" personId="{ann}" id="{F1}"><text>Far comment</text></threadedComment>"#,
    );
    threaded.push_str("</ThreadedComments>");

    let shapes: String = ["B2", "C2", "E2", "B80"]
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
        if name.eq_ignore_ascii_case("xl/_rels/workbook.xml.rels") {
            let xml = String::from_utf8(body).unwrap().replacen(
                "</Relationships>",
                concat!(
                    r#"<Relationship Id="rId99" "#,
                    r#"Type="http://schemas.microsoft.com/office/2017/10/relationships/person" "#,
                    r#"Target="persons/person.xml"/></Relationships>"#,
                ),
                1,
            );
            body = xml.into_bytes();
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
    out.start_file("xl/persons/person.xml", options).unwrap();
    out.write_all(persons.as_bytes()).unwrap();

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("keyboard-thread.xlsx");
    std::fs::write(&path, out.finish().unwrap().into_inner()).unwrap();
    zenkai_engine::open_xlsx(&path).unwrap().workbook
}

fn active_cell(app: &mut Harness<'_>) -> CellPos {
    app.update(|ws, cx| ws.grid.read(cx).selection().active)
}

#[gpui_kit::test]
fn keyboard_opens_thread_card_scrolls_with_keys_and_closes_back_to_grid(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, keyboard_thread_workbook());
    let grid_focus = app.update(|ws, cx| ws.grid.focus_handle(cx));
    let card_focus = app.update(|ws, _| ws.note_card_focus_handle());

    // Shift+F2 on a threaded comment opens the card immediately with focus and description.
    app.select("B2");
    assert_eq!(
        app.update(|ws, cx| ws.active_cell_note_menu(cx)),
        NoteEntry::ShowComment
    );
    app.press("shift-f2");
    assert!(app.drawn_bounds("note-card").is_some());
    assert!(app.is_focused(&card_focus));
    assert_eq!(
        app.update(|ws, _| ws.shown_note_card_description())
            .as_deref(),
        Some("Comment: Ann: Check total; Unknown person: Following up; Bob: Looks good")
    );

    // Moving the pointer over another noted cell does not close or replace the keyboard card.
    let e2 = cell_center(&mut app, "E2");
    app.move_mouse_to(e2);
    app.advance(Duration::from_millis(500));
    assert!(app.drawn_bounds("note-card").is_some());
    assert!(app.is_focused(&card_focus));
    assert_eq!(
        app.update(|ws, _| ws.shown_note_card_description())
            .as_deref(),
        Some("Comment: Ann: Check total; Unknown person: Following up; Bob: Looks good")
    );

    // Esc closes the card and returns focus to the grid on the same cell.
    app.press("escape");
    assert!(app.drawn_bounds("note-card").is_none());
    assert!(app.is_focused(&grid_focus));
    assert_eq!(active_cell(&mut app), pos("B2"));

    // Shift+F2 again opens and closes back to the grid.
    app.press("shift-f2");
    assert!(app.drawn_bounds("note-card").is_some());
    assert!(app.is_focused(&card_focus));
    app.press("shift-f2");
    assert!(app.drawn_bounds("note-card").is_none());
    assert!(app.is_focused(&grid_focus));
    assert_eq!(active_cell(&mut app), pos("B2"));

    // Tall thread: Up, Down, Page Up, Page Down, Home, End scroll the card while selection stays.
    app.select("C2");
    app.press("shift-f2");
    assert!(app.drawn_bounds("note-card").is_some());
    assert!(app.is_focused(&card_focus));
    let max_scroll = app.update(|ws, _| ws.note_card_max_scroll_y());
    assert!(
        max_scroll > 100.0,
        "tall thread must overflow: {max_scroll}"
    );
    let scroll_y = |app: &mut Harness<'_>| app.update(|ws, _| ws.note_card_scroll_offset_y());
    assert_eq!(scroll_y(&mut app), 0.0);

    app.press("down");
    let after_down = scroll_y(&mut app);
    assert!(after_down < 0.0, "down did not scroll: {after_down}");
    assert_eq!(active_cell(&mut app), pos("C2"));

    app.press("pagedown");
    let after_pagedown = scroll_y(&mut app);
    assert!(
        after_pagedown < after_down,
        "pagedown did not scroll further: {after_pagedown} vs {after_down}"
    );
    assert_eq!(active_cell(&mut app), pos("C2"));

    app.press("up");
    let after_up = scroll_y(&mut app);
    assert!(
        after_up > after_pagedown && after_up <= 0.0,
        "up did not scroll back: {after_up} vs {after_pagedown}"
    );
    assert_eq!(active_cell(&mut app), pos("C2"));

    app.press("end");
    let after_end = scroll_y(&mut app);
    assert!(
        (after_end + max_scroll).abs() < 1.0,
        "end did not reach bottom: {after_end} vs -{max_scroll}"
    );
    assert_eq!(active_cell(&mut app), pos("C2"));

    app.press("pageup");
    let after_pageup = scroll_y(&mut app);
    assert!(
        after_pageup > after_end,
        "pageup did not scroll up: {after_pageup} vs {after_end}"
    );
    assert_eq!(active_cell(&mut app), pos("C2"));

    app.press("home");
    assert_eq!(scroll_y(&mut app), 0.0);
    assert_eq!(active_cell(&mut app), pos("C2"));

    // Typing a character closes the card and never reaches the cell.
    app.type_text("z");
    assert!(app.drawn_bounds("note-card").is_none());
    assert!(app.is_focused(&grid_focus));
    assert!(app.update(|ws, cx| ws.grid.read(cx).editor().is_none()));
    assert_eq!(app.input("C2"), "tall");
}

#[gpui_kit::test]
fn keyboard_thread_card_works_read_only_off_screen_closes_on_navigation_and_keeps_plain_editor(
    cx: &mut TestAppContext,
) {
    let mut app = Harness::open(cx, keyboard_thread_workbook());
    let grid_focus = app.update(|ws, cx| ws.grid.focus_handle(cx));
    let card_focus = app.update(|ws, _| ws.note_card_focus_handle());

    // Plain note still opens the note editor.
    app.select("E2");
    assert_eq!(
        app.update(|ws, cx| ws.active_cell_note_menu(cx)),
        NoteEntry::Edit
    );
    app.press("shift-f2");
    assert!(app.update(|ws, _| ws.note_editor.is_some()));
    assert!(app.drawn_bounds("note-editor").is_some());
    app.press("escape");
    assert!(app.update(|ws, _| ws.note_editor.is_none()));

    // Off-screen threaded cell scrolls into view first and stays open.
    app.select("B80");
    app.update(|ws, cx| {
        let mut state = ws.grid.read(cx).view_state();
        state.top = RowIdx::default();
        state.left = ColIdx::default();
        ws.grid.update(cx, |grid, cx| grid.restore_view(state, cx));
    });
    app.settle();
    assert!(app.update(|ws, cx| ws.grid.read(cx).note_cell_rect(pos("B80")).is_none()));
    app.press("shift-f2");
    assert!(app.update(|ws, cx| ws.grid.read(cx).note_cell_rect(pos("B80")).is_some()));
    assert!(app.drawn_bounds("note-card").is_some());
    assert!(app.is_focused(&card_focus));

    // Clicking outside closes the card.
    let card = app.drawn_bounds("note-card").unwrap();
    let grid_bounds = app.drawn_bounds("grid").unwrap();
    let outside = if card.origin.x > grid_bounds.origin.x + px(80.0) {
        point(grid_bounds.origin.x + px(60.0), card.center().y)
    } else {
        point(card.right() + px(40.0), card.center().y)
    };
    assert!(!card.contains(&outside));
    app.click_at(outside);
    assert!(app.drawn_bounds("note-card").is_none());

    // Read-only workbook opens a threaded comment via EditNote and the command palette.
    app.update(|ws, _| {
        ws.documents.active_mut().unwrap().read_only = true;
    });
    app.select("B2");
    app.dispatch(actions::EditNote);
    assert!(app.drawn_bounds("note-card").is_some());
    assert!(app.is_focused(&card_focus));

    // Scrolling the sheet closes the keyboard card.
    app.wheel_down_over("grid", 3.0);
    assert!(app.drawn_bounds("note-card").is_none());
    assert!(app.is_focused(&grid_focus));

    // Opening from the command palette opens and focuses the keyboard card.
    app.dispatch(actions::TogglePalette);
    app.type_text(t!("palette.edit_note"));
    app.press("enter");
    assert!(app.update(|ws, _| ws.palette.is_none()));
    assert!(app.drawn_bounds("note-card").is_some());
    assert!(app.is_focused(&card_focus));

    // Opening the palette closes the keyboard card.
    app.dispatch(actions::TogglePalette);
    assert!(app.drawn_bounds("note-card").is_none());
    app.press("escape");
    assert!(app.is_focused(&grid_focus));

    // Opening Find closes the keyboard card.
    app.press("shift-f2");
    assert!(app.drawn_bounds("note-card").is_some());
    app.dispatch(actions::Find);
    assert!(app.drawn_bounds("note-card").is_none());
    app.press("escape");
    assert!(app.is_focused(&grid_focus));

    // Changing the sheet closes the keyboard card.
    app.press("shift-f2");
    assert!(app.drawn_bounds("note-card").is_some());
    app.dispatch(actions::NextSheet);
    assert_eq!(app.with_workbook(|_, sheet| sheet), SheetId(1));
    assert!(app.drawn_bounds("note-card").is_none());
    assert!(app.is_focused(&grid_focus));
}

#[gpui_kit::test]
fn nothing_acts_behind_a_comment_that_is_being_read(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, keyboard_thread_workbook());
    let grid_focus = app.update(|ws, cx| ws.grid.focus_handle(cx));
    app.select("B2");
    let before = app.input("B2");

    for key in ["ctrl-v", "ctrl-x", "ctrl-z", "ctrl-y"] {
        app.press("shift-f2");
        assert!(app.drawn_bounds("note-card").is_some(), "{key}");
        app.press(key);
        assert_eq!(app.input("B2"), before, "{key}");
        app.press("escape");
        assert!(app.drawn_bounds("note-card").is_none(), "{key}");
        assert!(app.is_focused(&grid_focus), "{key}");
    }
    for key in ["tab", "shift-tab", "ctrl-b", "ctrl-d"] {
        app.select("B2");
        app.press("shift-f2");
        assert!(app.drawn_bounds("note-card").is_some(), "{key}");
        app.press(key);
        assert!(app.drawn_bounds("note-card").is_none(), "{key}");
        assert!(app.is_focused(&grid_focus), "{key}");
        assert_eq!(active_cell(&mut app), pos("B2"), "{key}");
    }
}

#[gpui_kit::test]
fn a_comment_closes_when_its_row_hides_or_the_focus_leaves_it(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, keyboard_thread_workbook());
    let grid_focus = app.update(|ws, cx| ws.grid.focus_handle(cx));
    app.select("B2");
    app.press("shift-f2");
    assert!(app.drawn_bounds("note-card").is_some());
    app.press("ctrl-9");
    assert!(app.update(|ws, _| !ws.note_card_is_keyboard_open()));
    assert!(app.is_focused(&grid_focus));
    app.undo();

    app.select("B2");
    app.press("shift-f2");
    assert!(app.update(|ws, _| ws.note_card_is_keyboard_open()));
    app.press("f6");
    app.settle();
    assert!(!app.is_focused(&grid_focus));
    assert!(app.update(|ws, _| !ws.note_card_is_keyboard_open()));
    assert!(app.drawn_bounds("note-card").is_none());
    app.press("shift-f6");
    assert!(app.is_focused(&grid_focus));

    app.select("B80");
    app.press("shift-f2");
    assert!(app.update(|ws, _| ws.note_card_is_keyboard_open()));
    app.resize_height(240.0);
    app.next_frame();
    app.settle();
    assert!(app.update(|ws, cx| ws.grid.read(cx).note_cell_rect(pos("B80")).is_none()));
    assert!(app.update(|ws, _| !ws.note_card_is_keyboard_open()));
    assert!(app.is_focused(&grid_focus));
}

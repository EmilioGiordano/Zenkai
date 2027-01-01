use std::io::{Cursor, Read, Write};
use std::time::Duration;

use gpui_kit::{Pixels, Point, TestAppContext, point, px};
use rust_xlsxwriter::Formula;
use zenkai_engine::Workbook;
use zenkai_types::{CellPos, Range};
use zip::write::SimpleFileOptions;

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

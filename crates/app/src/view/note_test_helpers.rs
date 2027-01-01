use std::io::{Cursor, Read, Write};
use std::path::PathBuf;

use gpui_kit::{Pixels, Point, point, px};
use zenkai_engine::{Engine, EngineError, Opened, Workbook};
use zenkai_types::CellPos;
use zip::write::SimpleFileOptions;

use super::harness::Harness;

pub(super) fn pos(a1: &str) -> CellPos {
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

pub(super) fn build_notes_xlsx(
    comments_xml: &str,
    cells: &[&str],
    threaded_xml: Option<&str>,
    extra_sheet: bool,
) -> (Opened, tempfile::TempDir, PathBuf) {
    let mut source = rust_xlsxwriter::Workbook::new();
    let sheet = source.add_worksheet();
    sheet.write_number(0, 0, 10.0).unwrap();
    sheet.write_number(1, 1, 20.0).unwrap();
    sheet.write_string(1, 2, "plain").unwrap();
    if extra_sheet {
        source.add_worksheet().write_number(0, 0, 99.0).unwrap();
    }
    let base = source.save_to_buffer().unwrap();

    let shapes: String = cells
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
    let thread_rel = if threaded_xml.is_some() {
        r#"<Relationship Id="rId3" Type="http://schemas.microsoft.com/office/2017/10/relationships/threadedComment" Target="../threadedComments/threadedComment1.xml"/>"#
    } else {
        ""
    };
    let rels = format!(
        concat!(
            r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#,
            r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">"#,
            r#"<Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/vmlDrawing" Target="../drawings/vmlDrawing1.vml"/>"#,
            r#"<Relationship Id="rId2" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/comments" Target="../comments1.xml"/>"#,
            r#"{}</Relationships>"#,
        ),
        thread_rel
    );
    out.start_file("xl/worksheets/_rels/sheet1.xml.rels", options)
        .unwrap();
    out.write_all(rels.as_bytes()).unwrap();
    out.start_file("xl/comments1.xml", options).unwrap();
    out.write_all(comments_xml.as_bytes()).unwrap();
    out.start_file("xl/drawings/vmlDrawing1.vml", options)
        .unwrap();
    out.write_all(vml.as_bytes()).unwrap();
    if let Some(threaded) = threaded_xml {
        out.start_file("xl/threadedComments/threadedComment1.xml", options)
            .unwrap();
        out.write_all(threaded.as_bytes()).unwrap();
    }

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("notes.xlsx");
    std::fs::write(&path, out.finish().unwrap().into_inner()).unwrap();
    let opened = zenkai_engine::open_xlsx(&path).unwrap();
    (opened, dir, path)
}

pub(super) fn plain_notes_opened(extra_sheet: bool) -> (Opened, tempfile::TempDir, PathBuf) {
    let comments = concat!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#,
        r#"<comments xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">"#,
        r#"<authors><author>Alice</author></authors><commentList>"#,
        r#"<comment ref="B2" authorId="0"><text><t>Alice:&#10;Check total</t></text></comment>"#,
        r#"<comment ref="C2" authorId="0"><text><t>Plain note</t></text></comment>"#,
        r#"<comment ref="G2" authorId="0"><text><t>Inner note</t></text></comment>"#,
        r#"</commentList></comments>"#,
    );
    build_notes_xlsx(comments, &["B2", "C2", "G2"], None, extra_sheet)
}

pub(super) fn plain_notes_book() -> Workbook {
    plain_notes_opened(true).0.workbook
}

pub(super) fn note_text_at(app: &mut Harness<'_>, a1: &str) -> Option<String> {
    let target = pos(a1);
    app.with_workbook(|wb, sheet| {
        wb.cell_notes(sheet)
            .unwrap()
            .iter()
            .find(|note| note.at == target)
            .map(|note| note.text.to_string())
    })
}

pub(super) fn note_author_at(app: &mut Harness<'_>, a1: &str) -> Option<Option<String>> {
    let target = pos(a1);
    app.with_workbook(|wb, sheet| {
        wb.cell_notes(sheet)
            .unwrap()
            .iter()
            .find(|note| note.at == target)
            .map(|note| note.author.as_deref().map(str::to_string))
    })
}

pub(super) fn editor_text(app: &mut Harness<'_>) -> Option<String> {
    app.update(|workspace, cx| {
        workspace
            .note_editor
            .as_ref()
            .map(|editor| editor.input.read(cx).value().to_string())
    })
}

pub(super) fn editor_open(app: &mut Harness<'_>) -> bool {
    app.update(|workspace, _| workspace.note_editor.is_some())
}

pub(super) fn is_dirty(app: &mut Harness<'_>) -> bool {
    app.update(|workspace, _| workspace.documents.active().is_some_and(|doc| doc.dirty))
}

pub(super) fn undo_depth(app: &mut Harness<'_>) -> usize {
    app.with_workbook(|wb, _| wb.undo_depth())
}

pub(super) fn clipboard_text(app: &mut Harness<'_>) -> Option<String> {
    app.update_app(|cx| cx.read_from_clipboard().and_then(|item| item.text()))
}

pub(super) fn cell_center(app: &mut Harness<'_>, a1: &str) -> Point<Pixels> {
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

pub(super) fn mutate_workbook(
    app: &mut Harness<'_>,
    edit: impl FnOnce(&mut Workbook) -> Result<(), EngineError> + Send + 'static,
) {
    app.update_in_window(|workspace, window, cx| {
        let id = workspace.documents.active_id().unwrap();
        assert!(workspace.edit_document(id, window, cx, edit));
    });
}

use std::io::{Cursor, Read, Write};
use std::path::PathBuf;
use std::time::Duration;

use gpui_kit::{Focusable as _, Pixels, Point, TestAppContext, point, px};
use zenkai_engine::{Engine, Opened, Unsupported, Workbook, XlsxReader, open_xlsx_with};
use zenkai_grid::MenuTarget;
use zenkai_i18n::t;
use zenkai_types::{CellPos, ColIdx, Range, RowIdx, SheetId};
use zip::write::SimpleFileOptions;

use super::dialog_button::ANSWER_GRACE;
use super::harness::Harness;
use super::move_copy_paths::{block_editing, unblock_editing};
use super::workbooks::Opened as OpenedHow;
use super::{SAVE_AGAIN_POLL, Severity};
use crate::actions;
use crate::note_card::MAX_NOTE_UTF16;
use crate::selection_menu::{self, Entry, NoteMenu};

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

fn build_notes_xlsx(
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

fn plain_notes_opened(extra_sheet: bool) -> (Opened, tempfile::TempDir, PathBuf) {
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

fn plain_notes_book() -> Workbook {
    plain_notes_opened(true).0.workbook
}

fn rich_and_threaded_opened() -> (Opened, tempfile::TempDir, PathBuf) {
    let comments = concat!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#,
        r#"<comments xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">"#,
        r#"<authors><author>Alice</author><author>tc</author></authors><commentList>"#,
        r#"<comment ref="B2" authorId="0"><text><r><rPr><b/></rPr><t>Bold</t></r><r><t> plain</t></r></text></comment>"#,
        r#"<comment ref="D2" authorId="1"><text><t>[Threaded comment]&#10;placeholder</t></text></comment>"#,
        r#"</commentList></comments>"#,
    );
    let threaded = concat!(
        r#"<ThreadedComments xmlns="http://schemas.microsoft.com/office/spreadsheetml/2018/threadedcomments">"#,
        r#"<threadedComment ref="D2" id="{AA}"><text>reply</text></threadedComment>"#,
        r#"</ThreadedComments>"#,
    );
    build_notes_xlsx(comments, &["B2", "D2"], Some(threaded), false)
}

fn note_text_at(app: &mut Harness<'_>, a1: &str) -> Option<String> {
    let target = pos(a1);
    app.with_workbook(|wb, sheet| {
        wb.cell_notes(sheet)
            .unwrap()
            .iter()
            .find(|note| note.at == target)
            .map(|note| note.text.to_string())
    })
}

fn note_styled_at(app: &mut Harness<'_>, a1: &str) -> Option<bool> {
    let target = pos(a1);
    app.with_workbook(|wb, sheet| {
        wb.cell_notes(sheet)
            .unwrap()
            .iter()
            .find(|note| note.at == target)
            .map(|note| note.styled)
    })
}

fn editor_text(app: &mut Harness<'_>) -> Option<String> {
    app.update(|workspace, cx| {
        workspace
            .note_editor
            .as_ref()
            .map(|editor| editor.input.read(cx).value().to_string())
    })
}

fn editor_open(app: &mut Harness<'_>) -> bool {
    app.update(|workspace, _| workspace.note_editor.is_some())
}

fn is_dirty(app: &mut Harness<'_>) -> bool {
    app.update(|workspace, _| workspace.documents.active().is_some_and(|doc| doc.dirty))
}

fn undo_depth(app: &mut Harness<'_>) -> usize {
    app.with_workbook(|wb, _| wb.undo_depth())
}

fn clipboard_text(app: &mut Harness<'_>) -> Option<String> {
    app.update_app(|cx| cx.read_from_clipboard().and_then(|item| item.text()))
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

fn mutate_workbook(
    app: &mut Harness<'_>,
    edit: impl FnOnce(&mut Workbook) -> Result<(), zenkai_engine::EngineError> + Send + 'static,
) {
    app.update_in_window(|workspace, window, cx| {
        let id = workspace.documents.active_id().unwrap();
        assert!(workspace.edit_document(id, window, cx, edit));
    });
}

#[gpui_kit::test]
fn open_edit_save_undo_redo_and_menu_rows(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, plain_notes_book());

    app.select("A1");
    assert!(!app.update(|ws, cx| ws.active_cell_has_editable_note(cx)));
    app.press("shift-f2");
    assert!(!editor_open(&mut app));
    assert_eq!(
        app.notice_texts().first().map(String::as_str),
        Some(t!("note.none_here"))
    );

    app.select("B2");
    assert!(app.update(|ws, cx| ws.active_cell_has_editable_note(cx)));
    let menu_labels: Vec<&str> = selection_menu::entries(
        MenuTarget::Cells,
        false,
        NoteMenu {
            edit: true,
            delete: true,
        },
    )
    .into_iter()
    .filter_map(|entry| match entry {
        Entry::Item(label, _) => Some(label),
        Entry::Separator => None,
    })
    .collect();
    let edit_pos = menu_labels
        .iter()
        .position(|label| *label == t!("menu.edit_note"))
        .unwrap();
    assert_eq!(menu_labels[edit_pos + 1], t!("menu.delete_note"));

    app.press("shift-f2");
    assert!(editor_open(&mut app));
    assert!(app.drawn_bounds("note-editor").is_some());
    assert_eq!(editor_text(&mut app).as_deref(), Some("Check total"));

    // Hover card never shows while editor is open.
    let c2 = cell_center(&mut app, "C2");
    app.move_mouse_to(c2);
    app.advance(Duration::from_millis(400));
    assert!(app.drawn_bounds("note-card").is_none());

    app.type_text(" now");
    app.press("enter");
    app.type_text("line 2");
    app.press("escape");
    assert!(!editor_open(&mut app));
    assert_eq!(
        note_text_at(&mut app, "B2").as_deref(),
        Some("Check total now\nline 2")
    );
    assert!(is_dirty(&mut app));
    assert_eq!(undo_depth(&mut app), 1);

    app.undo();
    assert_eq!(note_text_at(&mut app, "B2").as_deref(), Some("Check total"));
    app.dispatch(actions::Redo);
    assert_eq!(
        note_text_at(&mut app, "B2").as_deref(),
        Some("Check total now\nline 2")
    );

    // Open from the menu and close with Tab, Shift+Tab, Shift+F2 and Ctrl+Enter.
    for (suffix, key) in [
        ("1", "tab"),
        ("2", "shift-tab"),
        ("3", "shift-f2"),
        ("4", "ctrl-enter"),
    ] {
        app.select("C2");
        app.dispatch(actions::EditNote);
        assert!(editor_open(&mut app), "{key}");
        app.type_text(suffix);
        app.press(key);
        assert!(!editor_open(&mut app), "{key}");
        assert!(
            note_text_at(&mut app, "C2").unwrap().ends_with(suffix),
            "{key}"
        );
    }
}

#[gpui_kit::test]
fn unchanged_close_leaves_document_clean_and_empty_text_deletes(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, plain_notes_book());
    app.select("B2");
    app.press("shift-f2");
    app.press("escape");
    assert!(!editor_open(&mut app));
    assert!(!is_dirty(&mut app));
    assert_eq!(undo_depth(&mut app), 0);

    app.press("shift-f2");
    app.update_in_window(|workspace, window, cx| {
        if let Some(editor) = workspace.note_editor.as_ref() {
            editor
                .input
                .update(cx, |state, cx| state.set_value("", window, cx));
        }
    });
    app.press("escape");
    assert!(!editor_open(&mut app));
    assert_eq!(note_text_at(&mut app, "B2"), None);
    assert_eq!(
        app.notice_texts().first().map(String::as_str),
        Some(t!("note.deleted", count = 1, cell = pos("B2")).as_str())
    );
    app.undo();
    assert_eq!(note_text_at(&mut app, "B2").as_deref(), Some("Check total"));
}

#[gpui_kit::test]
fn ctrl_z_inside_editor_does_not_touch_workbook(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, plain_notes_book());
    app.select("A1");
    app.commit_to_selection("42");
    assert_eq!(app.input("A1"), "42");
    let depth_before = undo_depth(&mut app);

    app.select("B2");
    app.press("shift-f2");
    app.type_text(" extra");
    app.press("ctrl-z");

    assert!(editor_open(&mut app));
    assert_eq!(app.input("A1"), "42");
    assert_eq!(undo_depth(&mut app), depth_before);
    assert_eq!(note_text_at(&mut app, "B2").as_deref(), Some("Check total"));
}

#[gpui_kit::test]
fn the_text_never_reaches_the_hint_whatever_its_length(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, plain_notes_book());
    app.select("B2");
    app.press("shift-f2");
    for words in 0..60 {
        let text = "revisar ".repeat(words);
        app.update_in_window(|workspace, window, cx| {
            let input = workspace.note_editor.as_ref().unwrap().input.clone();
            input.update(cx, |input, cx| input.set_value(text, window, cx));
        });
        let hint = app.drawn_bounds("note-editor-hint").unwrap();
        let written = app.update(|workspace, cx| {
            let input = workspace.note_editor.as_ref().unwrap().input.read(cx);
            input.text_bounds().unwrap()
        });
        assert!(
            written.bottom() <= hint.top(),
            "{words} words end at {:?}, the hint starts at {:?}",
            written.bottom(),
            hint.top()
        );
    }
}

#[gpui_kit::test]
fn clicking_another_cell_saves_the_note_and_selects_it(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, plain_notes_book());
    app.select("B2");
    app.press("shift-f2");
    app.type_text(" saved");

    let a1 = cell_center(&mut app, "A1");
    app.click_at(a1);
    assert!(!editor_open(&mut app));
    assert_eq!(
        note_text_at(&mut app, "B2").as_deref(),
        Some("Check total saved")
    );
    let active = app.update(|ws, cx| ws.grid.read(cx).selection().active);
    assert_eq!(active, pos("A1"));
}

#[gpui_kit::test]
fn save_sheet_switch_workbook_switch_and_palette_write_the_note_first(cx: &mut TestAppContext) {
    let (opened, _dir, path) = plain_notes_opened(true);
    let mut app = Harness::open(cx, opened.workbook);
    app.update(|ws, _| {
        ws.documents.active_mut().unwrap().path = Some(path.clone());
    });

    // Save writes the note first.
    app.select("B2");
    app.press("shift-f2");
    app.type_text(" s1");
    app.dispatch(actions::Save);
    assert!(!editor_open(&mut app));
    assert_eq!(
        note_text_at(&mut app, "B2").as_deref(),
        Some("Check total s1")
    );
    app.advance(SAVE_AGAIN_POLL * 2);
    let reopened = zenkai_engine::open_xlsx(&path).unwrap().workbook;
    assert_eq!(
        reopened
            .cell_notes(SheetId(0))
            .unwrap()
            .iter()
            .find(|note| note.at == pos("B2"))
            .map(|note| note.text.as_ref()),
        Some("Check total s1")
    );

    // Sheet switch writes the note first.
    app.select("C2");
    app.press("shift-f2");
    app.type_text(" s2");
    app.dispatch(actions::NextSheet);
    assert!(!editor_open(&mut app));
    assert_eq!(app.with_workbook(|_, sheet| sheet), SheetId(1));
    app.dispatch(actions::PreviousSheet);
    assert_eq!(
        note_text_at(&mut app, "C2").as_deref(),
        Some("Plain note s2")
    );

    // Palette writes the note first.
    app.select("C2");
    app.press("shift-f2");
    app.type_text(" s3");
    app.dispatch(actions::TogglePalette);
    assert!(!editor_open(&mut app));
    assert!(app.update(|ws, _| ws.palette.is_some()));
    app.dispatch(actions::ClosePalette);
    assert_eq!(
        note_text_at(&mut app, "C2").as_deref(),
        Some("Plain note s2 s3")
    );

    // Workbook switch writes the note first.
    let first_id = app.update(|ws, _| ws.documents.active_id().unwrap());
    app.dispatch(actions::NewWorkbook);
    app.update_in_window(|ws, window, cx| ws.switch_to(first_id, window, cx));
    app.select("C2");
    app.press("shift-f2");
    app.type_text(" s4");
    app.dispatch(actions::NextDocument);
    assert!(!editor_open(&mut app));
    assert_ne!(app.update(|ws, _| ws.documents.active_id()), Some(first_id));
    app.update_in_window(|ws, window, cx| ws.switch_to(first_id, window, cx));
    assert_eq!(
        note_text_at(&mut app, "C2").as_deref(),
        Some("Plain note s2 s3 s4")
    );
}

#[gpui_kit::test]
fn busy_workbook_refuses_open_and_keeps_editor_open_on_close(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, plain_notes_book());
    app.select("B2");
    block_editing(&mut app);
    app.press("shift-f2");
    assert!(!editor_open(&mut app));
    assert_eq!(
        app.notice_texts().first().map(String::as_str),
        Some(t!("notice.still_calculating"))
    );

    unblock_editing(&mut app);
    app.press("shift-f2");
    assert!(editor_open(&mut app));
    app.type_text(" pending");

    block_editing(&mut app);
    app.press("escape");
    assert!(editor_open(&mut app));
    assert_eq!(
        editor_text(&mut app).as_deref(),
        Some("Check total pending")
    );
    assert_eq!(
        app.notice_texts().first().map(String::as_str),
        Some(t!("notice.still_calculating"))
    );

    // Sheet switch and workbook switch stop while busy.
    app.dispatch(actions::NextSheet);
    assert_eq!(app.with_workbook(|_, sheet| sheet), SheetId(0));
    assert!(editor_open(&mut app));
    app.dispatch(actions::NewWorkbook);
    assert_eq!(app.update(|ws, _| ws.documents.len()), 1);
    assert!(editor_open(&mut app));

    unblock_editing(&mut app);
    app.press("escape");
    assert!(!editor_open(&mut app));
    assert_eq!(
        note_text_at(&mut app, "B2").as_deref(),
        Some("Check total pending")
    );
}

#[gpui_kit::test]
fn read_only_workbook_opens_a_note_to_read_and_refuses_typing(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, plain_notes_book());
    app.update(|ws, _| ws.documents.active_mut().unwrap().read_only = true);
    app.select("B2");

    app.press("shift-f2");
    assert!(editor_open(&mut app));
    assert_eq!(editor_text(&mut app).as_deref(), Some("Check total"));
    app.type_text(" nope");
    assert_eq!(editor_text(&mut app).as_deref(), Some("Check total"));
    app.press("escape");
    assert!(!editor_open(&mut app));
    assert_eq!(note_text_at(&mut app, "B2").as_deref(), Some("Check total"));
    assert!(!is_dirty(&mut app));
}

#[gpui_kit::test]
fn styled_note_asks_on_first_change_only_and_threaded_comment_is_read_only(
    cx: &mut TestAppContext,
) {
    let (opened, _dir, _path) = rich_and_threaded_opened();
    let mut app = Harness::open(cx, opened.workbook);

    // Threaded comment: Shift+F2 shows notice and menu does not show Edit note.
    app.select("D2");
    assert!(!app.update(|ws, cx| ws.active_cell_has_editable_note(cx)));
    app.press("shift-f2");
    assert!(!editor_open(&mut app));
    assert_eq!(
        app.notice_texts().first().map(String::as_str),
        Some(t!("note.threaded"))
    );

    // Styled note: opens without dialog.
    app.select("B2");
    assert_eq!(note_styled_at(&mut app, "B2"), Some(true));
    app.press("shift-f2");
    assert!(editor_open(&mut app));
    assert!(app.drawn_bounds("note-dialog").is_none());

    // First change asks; Cancel reverts and returns focus to the editor.
    app.type_text("!");
    assert!(app.drawn_bounds("note-dialog").is_some());
    app.click_center("note-style-cancel");
    assert!(app.drawn_bounds("note-dialog").is_none());
    assert_eq!(editor_text(&mut app).as_deref(), Some("Bold plain"));
    assert!(app.update_in(|ws, window, cx| ws.note_editor_holds_focus(window, cx)));

    // Changing again asks again; Edit anyway lets edits proceed without asking again.
    app.type_text("?");
    assert!(app.drawn_bounds("note-dialog").is_some());
    app.click_center("note-style-go-on");
    assert!(app.drawn_bounds("note-dialog").is_none());
    assert_eq!(editor_text(&mut app).as_deref(), Some("Bold plain?"));
    app.type_text("!");
    assert!(app.drawn_bounds("note-dialog").is_none());
    app.press("escape");
    assert_eq!(
        note_text_at(&mut app, "B2").as_deref(),
        Some("Bold plain?!")
    );
    assert_eq!(note_styled_at(&mut app, "B2"), Some(false));
}

#[gpui_kit::test]
fn agent_changing_note_meanwhile_offers_escape_keep_theirs_and_keep_mine(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, plain_notes_book());
    app.select("B2");
    app.press("shift-f2");
    assert!(app.update(|ws, cx| ws.user_is_editing(cx)));
    app.type_text(" mine");

    mutate_workbook(&mut app, |wb| {
        wb.set_note_text(SheetId(0), pos("B2"), "Agent version")
            .map(|_| ())
    });
    assert!(app.drawn_bounds("note-dialog").is_some());

    // Focus starts on the copying button (Keep theirs and copy mine); Esc returns to editor.
    app.press("escape");
    assert!(app.drawn_bounds("note-dialog").is_none());
    assert_eq!(editor_text(&mut app).as_deref(), Some("Check total mine"));

    // Closing re-opens the dialog; Enter activates the initially focused copying button.
    app.press("escape");
    assert!(app.drawn_bounds("note-dialog").is_some());
    app.press("enter");
    assert!(app.drawn_bounds("note-dialog").is_some());
    app.advance(ANSWER_GRACE);
    app.press("enter");
    assert!(!editor_open(&mut app));
    assert_eq!(
        note_text_at(&mut app, "B2").as_deref(),
        Some("Agent version")
    );
    assert_eq!(
        clipboard_text(&mut app).as_deref(),
        Some("Check total mine")
    );

    // Repeat and choose Replace (keep mine).
    app.press("shift-f2");
    app.type_text(" override");
    mutate_workbook(&mut app, |wb| {
        wb.set_note_text(SheetId(0), pos("B2"), "Agent v2")
            .map(|_| ())
    });
    assert!(app.drawn_bounds("note-dialog").is_some());
    app.click_center("note-conflict-keep-mine");
    assert!(!editor_open(&mut app));
    assert_eq!(
        note_text_at(&mut app, "B2").as_deref(),
        Some("Agent version override")
    );
}

#[gpui_kit::test]
fn agent_changing_a_note_the_user_only_reads_asks_nothing(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, plain_notes_book());
    app.select("B2");
    app.press("shift-f2");
    mutate_workbook(&mut app, |wb| {
        wb.set_note_text(SheetId(0), pos("B2"), "Agent version")
            .map(|_| ())
    });
    assert!(app.drawn_bounds("note-dialog").is_none());
    app.press("escape");
    assert!(!editor_open(&mut app));
    assert_eq!(
        note_text_at(&mut app, "B2").as_deref(),
        Some("Agent version")
    );
}

#[gpui_kit::test]
fn agent_deleting_note_meanwhile_offers_escape_copy_and_discard(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, plain_notes_book());
    app.select("B2");
    app.press("shift-f2");
    app.type_text(" kept");

    mutate_workbook(&mut app, |wb| {
        wb.delete_notes(SheetId(0), &[Range::single(pos("B2"))])
            .map(|_| ())
    });
    assert!(app.drawn_bounds("note-dialog").is_some());

    // Esc returns to editor with text.
    app.press("escape");
    assert!(app.drawn_bounds("note-dialog").is_none());
    assert_eq!(editor_text(&mut app).as_deref(), Some("Check total kept"));

    // Closing re-opens dialog with focus on Copy the text; Enter copies and closes.
    app.press("escape");
    assert!(app.drawn_bounds("note-dialog").is_some());
    app.press("enter");
    assert!(app.drawn_bounds("note-dialog").is_some());
    app.advance(ANSWER_GRACE);
    app.press("enter");
    assert!(!editor_open(&mut app));
    assert_eq!(note_text_at(&mut app, "B2"), None);
    assert_eq!(
        clipboard_text(&mut app).as_deref(),
        Some("Check total kept")
    );

    // Repeat on C2 and choose Discard.
    app.select("C2");
    app.press("shift-f2");
    app.type_text(" bye");
    mutate_workbook(&mut app, |wb| {
        wb.delete_notes(SheetId(0), &[Range::single(pos("C2"))])
            .map(|_| ())
    });
    assert!(app.drawn_bounds("note-dialog").is_some());
    app.click_center("note-gone-discard");
    assert!(!editor_open(&mut app));
    assert_eq!(note_text_at(&mut app, "C2"), None);
}

#[gpui_kit::test]
fn editor_follows_rows_inserted_above_and_edits_merged_inner_note(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, plain_notes_book());
    app.select("B2");
    app.press("shift-f2");
    app.type_text(" moved");

    mutate_workbook(&mut app, |wb| {
        wb.insert_rows(SheetId(0), RowIdx::clamped(0), 2)
    });
    assert!(editor_open(&mut app));
    assert!(app.drawn_bounds("note-dialog").is_none());
    app.press("escape");
    assert_eq!(note_text_at(&mut app, "B2"), None);
    assert_eq!(
        note_text_at(&mut app, "B4").as_deref(),
        Some("Check total moved")
    );

    // Merged area F1:G2 moved to F3:G4; inner note sits on G4.
    app.select("F3");
    assert!(app.update(|ws, cx| ws.active_cell_has_editable_note(cx)));
    app.press("shift-f2");
    assert_eq!(editor_text(&mut app).as_deref(), Some("Inner note"));
    app.type_text(" edited");
    app.press("escape");
    assert_eq!(
        note_text_at(&mut app, "G4").as_deref(),
        Some("Inner note edited")
    );
}

#[gpui_kit::test]
fn long_paste_is_cut_to_limit_and_open_notice_omits_plain_notes(cx: &mut TestAppContext) {
    let (plain, _dir1, _p1) = plain_notes_opened(false);
    let (threaded, _dir2, _p2) = rich_and_threaded_opened();
    assert!(plain.unsupported.contains(&Unsupported::Comments));
    assert!(
        plain
            .workbook
            .unshown_unsupported(&plain.unsupported)
            .is_empty()
    );
    assert!(
        threaded
            .workbook
            .unshown_unsupported(&threaded.unsupported)
            .contains(&Unsupported::Comments)
    );

    let mut app = Harness::open(cx, Workbook::new_empty().unwrap());
    app.update_in_window(|ws, window, cx| {
        ws.open_document(plain.workbook, None, plain.unsupported, window, cx);
        ws.announce_opened(None, OpenedHow::Requested, cx);
    });
    assert!(app.update(|ws, _| ws.notices.card().is_none()));

    app.select("C2");
    app.press("shift-f2");
    let huge = "a".repeat(MAX_NOTE_UTF16 + 20);
    app.update_in_window(|ws, window, cx| {
        if let Some(editor) = ws.note_editor.as_ref() {
            editor
                .input
                .update(cx, |state, cx| state.replace(huge, window, cx));
        }
    });
    assert_eq!(
        editor_text(&mut app).unwrap().encode_utf16().count(),
        MAX_NOTE_UTF16
    );
    assert_eq!(
        app.notice_texts().first().map(String::as_str),
        Some(
            t!(
                "note.cut_to_limit",
                max = zenkai_i18n::number(MAX_NOTE_UTF16 as u64)
            )
            .as_str()
        )
    );
    assert_eq!(
        app.notice_severity(&t!(
            "note.cut_to_limit",
            max = zenkai_i18n::number(MAX_NOTE_UTF16 as u64)
        )),
        Some(Severity::Warning)
    );

    app.update_in_window(|ws, window, cx| {
        ws.open_document(threaded.workbook, None, threaded.unsupported, window, cx);
        ws.announce_opened(None, OpenedHow::Requested, cx);
    });
    let card_text = app
        .update(|ws, _| ws.notices.card().map(|card| card.text.to_string()))
        .expect("threaded comment still warns on open");
    assert!(
        card_text.contains(t!("unsupported.comments")),
        "{card_text}"
    );
}

#[gpui_kit::test]
fn deleting_the_cell_of_the_note_never_gives_its_text_to_a_twin(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, plain_notes_book());
    mutate_workbook(&mut app, |wb| {
        wb.set_note_text(SheetId(0), pos("B2"), "Plain note")
            .map(|_| ())
    });
    app.select("B2");
    app.press("shift-f2");
    app.type_text(" typed");
    mutate_workbook(&mut app, |wb| {
        wb.delete_columns(SheetId(0), ColIdx::clamped(1), 1)
    });
    assert!(app.drawn_bounds("note-gone-discard").is_some());
    app.click_center("note-gone-discard");
    assert_eq!(note_text_at(&mut app, "B2").as_deref(), Some("Plain note"));
}

#[gpui_kit::test]
fn sorting_the_rows_under_the_editor_takes_it_with_its_note(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, plain_notes_book());
    app.select("B2");
    app.press("shift-f2");
    app.type_text(" sorted");
    mutate_workbook(&mut app, |wb| {
        wb.set_input(SheetId(0), pos("B3"), "5")?;
        let range = Range::parse_a1("B2:C3").unwrap();
        wb.sort(SheetId(0), range, ColIdx::clamped(1), false)
    });
    assert!(editor_open(&mut app));
    assert!(app.drawn_bounds("note-dialog").is_none());
    app.press("escape");
    assert_eq!(
        note_text_at(&mut app, "B3").as_deref(),
        Some("Check total sorted")
    );
    assert_eq!(note_text_at(&mut app, "B2"), None);
}

#[gpui_kit::test]
fn a_command_under_the_editor_writes_the_note_first(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, plain_notes_book());
    app.select("C2");
    app.press("shift-f2");
    app.type_text(" first");
    let depth = undo_depth(&mut app);
    app.press("ctrl-b");
    assert!(!editor_open(&mut app));
    assert_eq!(
        note_text_at(&mut app, "C2").as_deref(),
        Some("Plain note first")
    );
    assert_eq!(undo_depth(&mut app), depth + 2);

    // Held back while the note waits for an answer.
    app.press("shift-f2");
    app.type_text(" second");
    mutate_workbook(&mut app, |wb| {
        wb.set_note_text(SheetId(0), pos("C2"), "Agent version")
            .map(|_| ())
    });
    assert!(app.drawn_bounds("note-dialog").is_some());
    let depth = undo_depth(&mut app);
    app.dispatch(actions::ToggleItalic);
    assert_eq!(undo_depth(&mut app), depth);
    assert!(app.drawn_bounds("note-dialog").is_some());
}

#[gpui_kit::test]
fn a_workbook_opened_over_a_waiting_question_keeps_the_typed_text_in_a_notice(
    cx: &mut TestAppContext,
) {
    let mut app = Harness::open(cx, plain_notes_book());
    app.select("B2");
    app.press("shift-f2");
    app.type_text(" kept");
    mutate_workbook(&mut app, |wb| {
        wb.delete_notes(SheetId(0), &[Range::single(pos("B2"))])
            .map(|_| ())
    });
    assert!(app.drawn_bounds("note-dialog").is_some());
    app.update_in_window(|ws, window, cx| {
        ws.open_document(Workbook::new_empty().unwrap(), None, Vec::new(), window, cx);
    });
    assert!(!editor_open(&mut app));
    let shown = app.update(|ws, _| {
        ws.notices
            .card()
            .and_then(|card| card.detail().map(|detail| detail.to_string()))
    });
    assert_eq!(shown.as_deref(), Some("Check total kept"));
}

#[gpui_kit::test]
fn notes_a_save_would_drop_are_shown_and_not_edited(cx: &mut TestAppContext) {
    let (_, _dir, path) = plain_notes_opened(false);
    let opened = open_xlsx_with(&path, XlsxReader::IronCalc).unwrap();
    let mut app = Harness::open(cx, opened.workbook);
    app.select("B2");
    assert!(!app.update(|ws, cx| ws.active_cell_has_editable_note(cx)));
    app.press("shift-f2");
    assert!(!editor_open(&mut app));
    assert_eq!(
        app.notice_texts().first().map(String::as_str),
        Some(t!("note.not_saved"))
    );
}

#[gpui_kit::test]
fn a_toggle_under_the_editor_reads_the_cell_after_the_note_is_written(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, plain_notes_book());
    let bold =
        |app: &mut Harness<'_>| app.with_workbook(|wb, sheet| wb.cell(sheet, pos("C2")).style.bold);
    app.select("C2");
    app.press("ctrl-b");
    assert!(bold(&mut app));
    app.press("shift-f2");
    app.type_text(" first");
    app.press("ctrl-b");
    assert!(!bold(&mut app));
    assert_eq!(
        note_text_at(&mut app, "C2").as_deref(),
        Some("Plain note first")
    );
}

#[gpui_kit::test]
fn a_click_outside_closes_the_editor_without_the_focus_except_from_its_menu(
    cx: &mut TestAppContext,
) {
    let mut app = Harness::open(cx, plain_notes_book());
    let leave = |app: &mut Harness<'_>| {
        app.update_in_window(|ws, window, cx| {
            let focus = ws.grid.focus_handle(cx);
            window.focus(&focus, cx);
        });
    };
    app.select("B2");
    app.press("shift-f2");
    app.type_text(" kept");
    leave(&mut app);
    let elsewhere = cell_center(&mut app, "A8");
    app.click_at(elsewhere);
    assert!(!editor_open(&mut app));
    assert_eq!(
        note_text_at(&mut app, "B2").as_deref(),
        Some("Check total kept")
    );

    app.select("B2");
    app.press("shift-f2");
    app.type_text(" twice");
    app.update(|ws, _| ws.note_editor.as_mut().unwrap().menu_asked = true);
    leave(&mut app);
    app.click_at(elsewhere);
    assert!(editor_open(&mut app));
    app.click_at(elsewhere);
    assert!(!editor_open(&mut app));
}

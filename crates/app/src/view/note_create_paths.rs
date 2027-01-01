use gpui_kit::{BorrowAppContext as _, Focusable as _, TestAppContext};
use zenkai_engine::{Engine, Workbook, XlsxReader, open_xlsx_with};
use zenkai_grid::MenuTarget;
use zenkai_i18n::t;
use zenkai_types::{ColIdx, Range, RowIdx, SheetId};

use super::SAVE_AGAIN_POLL;
use super::harness::Harness;
use super::note_test_helpers::{
    cell_center, clipboard_text, editor_open, editor_text, is_dirty, mutate_workbook,
    note_author_at, note_text_at, plain_notes_book, plain_notes_opened, pos, undo_depth,
};
use crate::actions;
use crate::agent_settings::AgentConfig;
use crate::note_card::MAX_NOTE_UTF16;
use crate::selection_menu::{self, Entry, NoteEntry, NoteMenu};

fn set_signature(app: &mut Harness<'_>, author: &str, sign_notes: bool) {
    app.update_in_window(|workspace, window, cx| {
        cx.update_global::<AgentConfig, _>(|config, _| {
            config.state.current.general.note_author = author.to_string();
            config.state.current.general.sign_notes = sign_notes;
        });
        workspace.on_settings_changed(window, cx);
    });
}

fn input_is_focused(app: &mut Harness<'_>) -> bool {
    app.update_in(|workspace, window, cx| {
        workspace
            .note_editor
            .as_ref()
            .is_some_and(|editor| editor.input.focus_handle(cx).contains_focused(window, cx))
    })
}

fn signature_button_is_focused(app: &mut Harness<'_>) -> bool {
    app.update_in(|workspace, window, _| {
        workspace
            .note_editor
            .as_ref()
            .is_some_and(|editor| editor.signature_focus.is_focused(window))
    })
}

fn sortable_book() -> Workbook {
    let mut book = Workbook::new_empty().unwrap();
    let rows = vec![
        vec!["30".to_string()],
        vec!["10".to_string()],
        vec!["20".to_string()],
    ];
    book.set_inputs(SheetId(0), pos("A1"), &rows).unwrap();
    book.add_sheet().unwrap();
    book
}

#[gpui_kit::test]
fn new_note_from_shift_f2_menu_and_palette_with_undo_redo_and_reedit(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, Workbook::new_empty().unwrap());

    app.select("A1");
    assert_eq!(
        app.update(|ws, cx| ws.active_cell_note_menu(cx)),
        NoteEntry::New
    );
    let menu_labels: Vec<&str> = selection_menu::entries(
        MenuTarget::Cells,
        false,
        NoteMenu {
            entry: NoteEntry::New,
            delete: false,
        },
    )
    .into_iter()
    .filter_map(|entry| match entry {
        Entry::Item(label, _) => Some(label),
        Entry::Separator => None,
    })
    .collect();
    assert!(menu_labels.contains(&t!("menu.new_note")));
    assert!(!menu_labels.contains(&t!("menu.edit_note")));

    app.press("shift-f2");
    assert!(editor_open(&mut app));
    assert_eq!(editor_text(&mut app).as_deref(), Some(""));
    assert!(app.drawn_bounds("note-editor").is_some());
    assert!(app.drawn_bounds("note-editor-signature").is_none());

    app.type_text("First note");
    app.press("escape");
    assert!(!editor_open(&mut app));
    assert_eq!(note_text_at(&mut app, "A1").as_deref(), Some("First note"));
    assert_eq!(note_author_at(&mut app, "A1"), Some(None));
    assert!(is_dirty(&mut app));
    assert_eq!(undo_depth(&mut app), 1);

    app.undo();
    assert_eq!(note_text_at(&mut app, "A1"), None);
    app.dispatch(actions::Redo);
    assert_eq!(note_text_at(&mut app, "A1").as_deref(), Some("First note"));

    // Existing note shows Edit note, never signature buttons, even when signing is on.
    set_signature(&mut app, "Alice", true);
    assert_eq!(
        app.update(|ws, cx| ws.active_cell_note_menu(cx)),
        NoteEntry::Edit
    );
    app.press("shift-f2");
    assert_eq!(editor_text(&mut app).as_deref(), Some("First note"));
    assert!(app.drawn_bounds("note-editor-signature").is_none());
    app.type_text(" edited");
    app.press("escape");
    assert_eq!(
        note_text_at(&mut app, "A1").as_deref(),
        Some("First note edited")
    );
    assert_eq!(note_author_at(&mut app, "A1"), Some(None));

    // Menu action on an empty cell.
    set_signature(&mut app, "", false);
    app.select("B1");
    assert_eq!(
        app.update(|ws, cx| ws.active_cell_note_menu(cx)),
        NoteEntry::New
    );
    app.dispatch(actions::EditNote);
    assert!(editor_open(&mut app));
    app.type_text("From menu");
    app.press("escape");
    assert_eq!(note_text_at(&mut app, "B1").as_deref(), Some("From menu"));

    // Palette on an empty cell.
    app.select("C1");
    app.dispatch(actions::TogglePalette);
    assert!(app.update(|ws, _| ws.palette.is_some()));
    app.type_text(t!("palette.edit_note"));
    app.press("enter");
    assert!(app.update(|ws, _| ws.palette.is_none()));
    assert!(editor_open(&mut app));
    assert_eq!(editor_text(&mut app).as_deref(), Some(""));
    app.type_text("From palette");
    app.press("escape");
    assert_eq!(
        note_text_at(&mut app, "C1").as_deref(),
        Some("From palette")
    );
}

#[gpui_kit::test]
fn every_way_out_writes_a_new_note_once(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, Workbook::new_empty().unwrap());
    let mut depth = undo_depth(&mut app);
    for (a1, key) in [
        ("A1", "escape"),
        ("A2", "tab"),
        ("A3", "shift-tab"),
        ("A4", "ctrl-enter"),
    ] {
        app.select(a1);
        app.press("shift-f2");
        app.type_text("From the keys");
        app.press(key);
        assert!(!editor_open(&mut app), "{key}");
        assert_eq!(
            note_text_at(&mut app, a1).as_deref(),
            Some("From the keys"),
            "{key}"
        );
        depth += 1;
        assert_eq!(undo_depth(&mut app), depth, "{key}");
    }

    app.select("A5");
    app.press("shift-f2");
    app.type_text("From a click");
    let away = cell_center(&mut app, "C8");
    app.click_at(away);
    assert!(!editor_open(&mut app));
    assert_eq!(
        note_text_at(&mut app, "A5").as_deref(),
        Some("From a click")
    );
    assert_eq!(undo_depth(&mut app), depth + 1);
}

#[gpui_kit::test]
fn empty_new_note_leaves_workbook_clean_and_adds_no_undo_step(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, Workbook::new_empty().unwrap());
    app.select("A1");

    app.press("shift-f2");
    assert!(editor_open(&mut app));
    app.press("escape");
    assert!(!editor_open(&mut app));
    assert!(!is_dirty(&mut app));
    assert_eq!(undo_depth(&mut app), 0);
    assert_eq!(note_text_at(&mut app, "A1"), None);

    app.press("shift-f2");
    app.type_text("x");
    app.press("backspace");
    app.press("escape");
    assert!(!editor_open(&mut app));
    assert!(!is_dirty(&mut app));
    assert_eq!(undo_depth(&mut app), 0);
    assert_eq!(note_text_at(&mut app, "A1"), None);
}

#[gpui_kit::test]
fn merged_area_writes_new_note_to_first_cell_and_keeps_inner_note(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, plain_notes_book());

    // Existing note on inner cell G2 of merged area F1:G2 still opens G2.
    app.select("F1");
    assert_eq!(
        app.update(|ws, cx| ws.active_cell_note_menu(cx)),
        NoteEntry::Edit
    );
    app.press("shift-f2");
    assert_eq!(editor_text(&mut app).as_deref(), Some("Inner note"));
    assert_eq!(
        app.update(|ws, _| ws.note_editor.as_ref().map(|editor| editor.cell)),
        Some(pos("G2"))
    );
    app.press("escape");

    // Once G2's note is deleted, a new note on the merged area goes to F1.
    app.dispatch(actions::DeleteNote);
    assert_eq!(note_text_at(&mut app, "G2"), None);
    app.select("G2");
    assert_eq!(
        app.update(|ws, cx| ws.active_cell_note_menu(cx)),
        NoteEntry::New
    );
    app.press("shift-f2");
    assert_eq!(
        app.update(|ws, _| ws.note_editor.as_ref().map(|editor| editor.cell)),
        Some(pos("F1"))
    );
    app.type_text("Merged note");
    app.press("escape");
    assert_eq!(note_text_at(&mut app, "F1").as_deref(), Some("Merged note"));
    assert_eq!(note_text_at(&mut app, "G2"), None);
}

#[gpui_kit::test]
fn signed_note_toggles_by_button_keyboard_and_backspace_without_height_change(
    cx: &mut TestAppContext,
) {
    let mut app = Harness::open(cx, Workbook::new_empty().unwrap());
    set_signature(&mut app, "Ana", true);

    // Click X to unsign: height stays fixed, focus stays in text, written unsigned.
    app.select("A1");
    app.press("shift-f2");
    assert!(app.drawn_bounds("note-editor-signature").is_some());
    assert!(app.drawn_bounds("note-signature-off").is_some());
    assert!(app.drawn_bounds("note-signature-on").is_none());
    let signed_height = app.drawn_bounds("note-editor").unwrap().size.height;

    app.click_center("note-signature-off");
    assert!(app.drawn_bounds("note-signature-off").is_none());
    assert!(app.drawn_bounds("note-signature-on").is_some());
    assert_eq!(
        app.drawn_bounds("note-editor").unwrap().size.height,
        signed_height
    );
    assert!(input_is_focused(&mut app));

    app.type_text("Unsigned note");
    app.press("escape");
    assert_eq!(
        note_text_at(&mut app, "A1").as_deref(),
        Some("Unsigned note")
    );
    assert_eq!(note_author_at(&mut app, "A1"), Some(None));

    // Keyboard reachability: Shift+Tab reaches X / Sign as, Enter and Space toggle and return focus.
    app.select("B1");
    app.press("shift-f2");
    let signed_height = app.drawn_bounds("note-editor").unwrap().size.height;
    app.press("shift-tab");
    assert!(signature_button_is_focused(&mut app));
    app.press("enter");
    assert!(app.drawn_bounds("note-signature-on").is_some());
    assert!(input_is_focused(&mut app));
    assert_eq!(
        app.drawn_bounds("note-editor").unwrap().size.height,
        signed_height
    );

    app.press("shift-tab");
    assert!(signature_button_is_focused(&mut app));
    app.press("tab");
    assert!(input_is_focused(&mut app));
    app.press("shift-tab");
    assert!(signature_button_is_focused(&mut app));
    app.press("space");
    assert!(app.drawn_bounds("note-signature-off").is_some());
    assert!(input_is_focused(&mut app));
    assert_eq!(
        app.drawn_bounds("note-editor").unwrap().size.height,
        signed_height
    );

    app.type_text("Signed note");
    app.press("escape");
    assert_eq!(note_text_at(&mut app, "B1").as_deref(), Some("Signed note"));
    assert_eq!(
        note_author_at(&mut app, "B1"),
        Some(Some("Ana".to_string()))
    );

    // Backspace on empty text unsigns; click Sign as restores; Backspace with selection keeps signature;
    // Backspace at offset 0 with empty selection unsigns non-empty text.
    app.select("C1");
    app.press("shift-f2");
    app.press("backspace");
    assert!(app.drawn_bounds("note-signature-on").is_some());
    assert!(input_is_focused(&mut app));

    app.click_center("note-signature-on");
    assert!(app.drawn_bounds("note-signature-off").is_some());
    assert!(input_is_focused(&mut app));

    app.type_text("Hello");
    app.update_in_window(|ws, _, cx| {
        ws.note_editor
            .as_ref()
            .unwrap()
            .input
            .update(cx, |state, cx| state.set_selected_range(0..2, cx));
    });
    app.press("backspace");
    assert_eq!(editor_text(&mut app).as_deref(), Some("llo"));
    assert!(app.drawn_bounds("note-signature-off").is_some());

    app.update_in_window(|ws, _, cx| {
        ws.note_editor
            .as_ref()
            .unwrap()
            .input
            .update(cx, |state, cx| state.set_selected_range(0..0, cx));
    });
    app.press("backspace");
    assert_eq!(editor_text(&mut app).as_deref(), Some("llo"));
    assert!(app.drawn_bounds("note-signature-on").is_some());

    app.click_center("note-signature-on");
    assert!(app.drawn_bounds("note-signature-off").is_some());
    app.press("escape");
    assert_eq!(note_text_at(&mut app, "C1").as_deref(), Some("llo"));
    assert_eq!(
        note_author_at(&mut app, "C1"),
        Some(Some("Ana".to_string()))
    );

    // Length limit counts the signature line ("Ana:\n" = 5 UTF-16 units).
    app.select("D1");
    app.press("shift-f2");
    let huge = "a".repeat(MAX_NOTE_UTF16);
    app.update_in_window(|ws, window, cx| {
        if let Some(editor) = ws.note_editor.as_ref() {
            editor
                .input
                .update(cx, |state, cx| state.replace(huge, window, cx));
        }
    });
    assert_eq!(
        editor_text(&mut app).unwrap().encode_utf16().count(),
        MAX_NOTE_UTF16 - ("Ana".encode_utf16().count() + 2)
    );
    app.press("escape");
}

#[gpui_kit::test]
fn signature_hidden_when_setting_off_or_name_empty(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, Workbook::new_empty().unwrap());

    set_signature(&mut app, "Ana", false);
    app.select("A1");
    app.press("shift-f2");
    assert!(app.drawn_bounds("note-editor-signature").is_none());
    app.type_text("Switch off");
    app.press("escape");
    assert_eq!(note_text_at(&mut app, "A1").as_deref(), Some("Switch off"));
    assert_eq!(note_author_at(&mut app, "A1"), Some(None));

    set_signature(&mut app, "", true);
    app.select("B1");
    app.press("shift-f2");
    assert!(app.drawn_bounds("note-editor-signature").is_none());
    app.type_text("No name");
    app.press("escape");
    assert_eq!(note_text_at(&mut app, "B1").as_deref(), Some("No name"));
    assert_eq!(note_author_at(&mut app, "B1"), Some(None));
}

#[gpui_kit::test]
fn save_and_reopen_preserves_new_note_text_and_author(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("created-notes.xlsx");
    let mut source = rust_xlsxwriter::Workbook::new();
    source.add_worksheet().write_number(0, 0, 1.0).unwrap();
    source.save(&path).unwrap();
    let opened = zenkai_engine::open_xlsx(&path).unwrap();

    let mut app = Harness::open(cx, opened.workbook);
    app.update(|ws, _| {
        ws.documents.active_mut().unwrap().path = Some(path.clone());
    });

    set_signature(&mut app, "Marta", true);
    app.select("A1");
    app.press("shift-f2");
    app.type_text("Signed saved");
    app.press("escape");

    set_signature(&mut app, "Marta", false);
    app.select("B1");
    app.press("shift-f2");
    app.type_text("Unsigned saved");

    // The card is still open: saving writes its note first.
    app.dispatch(actions::Save);
    assert!(!editor_open(&mut app));
    app.advance(SAVE_AGAIN_POLL * 2);

    let reopened = zenkai_engine::open_xlsx(&path).unwrap().workbook;
    let notes = reopened.cell_notes(SheetId(0)).unwrap();
    let a1 = notes.iter().find(|note| note.at == pos("A1")).unwrap();
    assert_eq!(a1.text.as_ref(), "Signed saved");
    assert_eq!(a1.author.as_deref(), Some("Marta"));
    let b1 = notes.iter().find(|note| note.at == pos("B1")).unwrap();
    assert_eq!(b1.text.as_ref(), "Unsigned saved");
    assert_eq!(b1.author, None);
}

#[gpui_kit::test]
fn sort_deleted_row_and_agent_note_meanwhile_under_new_note(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, sortable_book());

    // Sort with empty new note closes silently.
    app.select("A1");
    app.press("shift-f2");
    mutate_workbook(&mut app, |wb| {
        wb.sort(
            SheetId(0),
            Range::parse_a1("A1:A3").unwrap(),
            ColIdx::clamped(0),
            false,
        )
    });
    assert!(!editor_open(&mut app));
    assert!(app.drawn_bounds("note-dialog").is_none());

    // Sort with typed new note opens cell-gone dialog; Copy keeps text in clipboard.
    app.select("A1");
    app.press("shift-f2");
    app.type_text("Draft before sort");
    mutate_workbook(&mut app, |wb| {
        wb.sort(
            SheetId(0),
            Range::parse_a1("A1:A3").unwrap(),
            ColIdx::clamped(0),
            true,
        )
    });
    assert!(app.drawn_bounds("note-gone-copy").is_some());
    app.click_center("note-gone-copy");
    assert!(!editor_open(&mut app));
    assert_eq!(
        clipboard_text(&mut app).as_deref(),
        Some("Draft before sort")
    );

    // Deleted row with empty new note closes silently.
    app.select("B2");
    app.press("shift-f2");
    mutate_workbook(&mut app, |wb| {
        wb.delete_rows(SheetId(0), RowIdx::clamped(1), 1)
    });
    assert!(!editor_open(&mut app));
    assert!(app.drawn_bounds("note-dialog").is_none());

    // Deleted row with typed new note opens cell-gone dialog; Discard drops it.
    app.select("B2");
    app.press("shift-f2");
    app.type_text("Draft before delete");
    mutate_workbook(&mut app, |wb| {
        wb.delete_rows(SheetId(0), RowIdx::clamped(1), 1)
    });
    assert!(app.drawn_bounds("note-gone-discard").is_some());
    app.click_center("note-gone-discard");
    assert!(!editor_open(&mut app));

    // Agent adds a note on the cell meanwhile: empty closes silently, keeping agent's note.
    app.select("C1");
    app.press("shift-f2");
    mutate_workbook(&mut app, |wb| {
        wb.add_note(SheetId(0), pos("C1"), Some("Agent"), "Agent first")
    });
    assert!(!editor_open(&mut app));
    assert!(app.drawn_bounds("note-dialog").is_none());
    assert_eq!(note_text_at(&mut app, "C1").as_deref(), Some("Agent first"));

    // Agent adds a note on the cell meanwhile with typed text: conflict dialog, Replace writes ours.
    app.select("D1");
    app.press("shift-f2");
    app.type_text("My new text");
    mutate_workbook(&mut app, |wb| {
        wb.add_note(SheetId(0), pos("D1"), Some("Agent"), "Agent version")
    });
    assert!(app.drawn_bounds("note-conflict-keep-mine").is_some());
    app.click_center("note-conflict-keep-mine");
    assert!(!editor_open(&mut app));
    assert_eq!(note_text_at(&mut app, "D1").as_deref(), Some("My new text"));
}

#[gpui_kit::test]
fn read_only_and_notes_only_shown_refuse_new_note(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, Workbook::new_empty().unwrap());
    app.update(|ws, _| ws.documents.active_mut().unwrap().read_only = true);
    app.select("A1");
    app.press("shift-f2");
    assert!(!editor_open(&mut app));
    assert_eq!(
        app.notice_texts().first().map(String::as_str),
        Some(t!("notice.read_only_refused"))
    );

    let (_, _dir, path) = plain_notes_opened(false);
    let opened = open_xlsx_with(&path, XlsxReader::IronCalc).unwrap();
    let mut app = Harness::open(cx, opened.workbook);
    app.select("A1");
    assert_eq!(
        app.update(|ws, cx| ws.active_cell_note_menu(cx)),
        NoteEntry::None
    );
    app.press("shift-f2");
    assert!(!editor_open(&mut app));
    assert_eq!(
        app.notice_texts().first().map(String::as_str),
        Some(t!("note.not_saved"))
    );
}

#[gpui_kit::test]
fn new_note_follows_rows_inserted_above_and_sheet_switch_writes_it(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, sortable_book());

    app.select("B2");
    app.press("shift-f2");
    app.type_text("Moved down");
    mutate_workbook(&mut app, |wb| {
        wb.insert_rows(SheetId(0), RowIdx::clamped(0), 2)
    });
    assert!(editor_open(&mut app));
    assert!(app.drawn_bounds("note-dialog").is_none());
    app.press("escape");
    assert!(!editor_open(&mut app));
    assert_eq!(note_text_at(&mut app, "B2"), None);
    assert_eq!(note_text_at(&mut app, "B4").as_deref(), Some("Moved down"));

    app.select("C2");
    app.press("shift-f2");
    app.type_text("Written on switch");
    app.dispatch(actions::NextSheet);
    assert!(!editor_open(&mut app));
    assert_eq!(app.with_workbook(|_, sheet| sheet), SheetId(1));
    app.dispatch(actions::PreviousSheet);
    assert_eq!(
        note_text_at(&mut app, "C2").as_deref(),
        Some("Written on switch")
    );
}

use gpui_kit::{MouseButton, TestAppContext};
use zenkai_engine::{Engine, EngineError, Workbook};
use zenkai_grid::EditMode;
use zenkai_i18n::t;
use zenkai_types::{CellPos, Language, Range, SheetId};

use super::Workspace;
use super::harness::Harness;
use crate::actions;

type Way = fn(&mut Harness<'_>);

// Longer than the 8,192 characters a formula may have, so the engine refuses it.
fn too_long() -> String {
    format!("=1{}", "+1".repeat(5_000))
}

fn open_with_5(cx: &mut TestAppContext) -> Harness<'_> {
    let mut book = Workbook::new_empty().unwrap();
    book.set_input(SheetId(0), CellPos::default(), "5").unwrap();
    let mut app = Harness::open(cx, book);
    app.select("A1");
    app
}

fn type_in_the_cell(app: &mut Harness<'_>, text: &str) {
    let text = text.to_string();
    app.update(|workspace, cx| {
        workspace.grid.update(cx, |grid, cx| {
            let caret = text.len();
            grid.begin_edit(CellPos::default(), text, caret, EditMode::Edit, cx)
        })
    });
}

fn type_in_the_bar(app: &mut Harness<'_>, text: &str) {
    let text = text.to_string();
    app.update_in_window(|workspace, window, cx| {
        workspace.open_formula_bar(window, cx);
        let bar = workspace.formula_bar.as_ref().expect("the bar is open");
        bar.input
            .update(cx, |input, cx| input.set_value(text, window, cx));
    });
}

fn typed_in(workspace: &Workspace, cx: &gpui_kit::App) -> Option<(CellPos, String)> {
    let editor = workspace.grid.read(cx).editor()?;
    Some((editor.pos, editor.text.clone()))
}

fn sheets(app: &mut Harness<'_>) -> usize {
    app.update(|workspace, _| workspace.documents.active().unwrap().sheets.len())
}

fn kept_in_a_notice(app: &mut Harness<'_>, text: &str) -> bool {
    app.update(|workspace, _| {
        workspace
            .notices
            .newest_first()
            .any(|notice| notice.detail().is_some_and(|detail| **detail == *text))
    })
}

#[gpui_kit::test]
fn a_refused_text_stays_in_the_editor(cx: &mut TestAppContext) {
    let ways: [(&str, Way); 11] = [
        ("Enter", |app| app.press("enter")),
        ("Tab", |app| app.press("tab")),
        ("Ctrl+Enter", |app| app.press("ctrl-enter")),
        ("a click on another cell", |app| app.click_center("grid")),
        ("a double click on another cell", |app| {
            app.press_grid(MouseButton::Left, 1);
            app.press_grid(MouseButton::Left, 2);
        }),
        ("a right click on another cell", |app| {
            app.press_grid(MouseButton::Right, 1)
        }),
        ("Ctrl+Down", |app| app.press("ctrl-down")),
        ("Quit", |app| app.dispatch(actions::Quit)),
        ("New sheet", |app| {
            app.update_in_window(|workspace, window, cx| workspace.add_sheet(window, cx))
        }),
        ("F6", |app| app.press("f6")),
        ("Save", |app| {
            app.update_in_window(|workspace, window, cx| {
                assert!(!workspace.enter_typed_text(window, cx));
            })
        }),
    ];
    let mut app = open_with_5(cx);
    let text = too_long();
    for (way, leave) in ways {
        app.select("A1");
        type_in_the_cell(&mut app, &text);
        let told = app.notice_texts().len();
        leave(&mut app);
        let typed = app.update(|workspace, cx| typed_in(workspace, cx));
        assert!(typed == Some((CellPos::default(), text.clone())), "{way}");
        let selected = app.update(|workspace, cx| workspace.grid.read(cx).selection().range());
        assert_eq!(selected, Range::single(CellPos::default()), "{way}");
        assert_eq!(app.input("A1"), "5", "{way}");
        assert_eq!(sheets(&mut app), 1, "{way}");
        assert!(app.notice_texts().len() > told, "{way}");
        let too_long = t!("notice.formula_too_long").to_string();
        assert!(app.notice_texts().contains(&too_long), "{way}");
        // With a menu open, Esc would close the menu and not the editor.
        app.press("escape");
        let typed = app.update(|workspace, cx| typed_in(workspace, cx));
        assert!(typed.is_none(), "{way}");
        assert_eq!(app.input("A1"), "5", "{way}");
    }
}

// C1:C2 is one array formula.
fn book_with_an_array() -> Workbook {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("array.xlsx");
    let mut source = rust_xlsxwriter::Workbook::new();
    source
        .add_worksheet()
        .write_array_formula(0, 2, 1, 2, "{=ROW(A1:A2)}")
        .unwrap();
    source.save(&path).unwrap();
    zenkai_engine::open_xlsx(&path).unwrap().workbook
}

#[gpui_kit::test]
fn ctrl_enter_that_would_split_an_array_keeps_the_text_and_the_selection(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, book_with_an_array());
    app.select("B1:C1");
    app.type_text("7");
    app.press("ctrl-enter");
    let (typed, selected) = app.update(|workspace, cx| {
        let selected = workspace.grid.read(cx).selection().range();
        (typed_in(workspace, cx), selected)
    });
    assert_eq!(typed, Some((CellPos::parse_a1("B1").unwrap(), "7".into())));
    assert_eq!(selected, Range::parse_a1("B1:C1").unwrap());
    assert_eq!(app.input("B1"), "");
}

// Each way of changing part of C1:C2, told with the words of Excel in both languages.
#[gpui_kit::test]
fn an_edit_of_part_of_an_array_is_refused_in_the_language_of_the_interface(
    cx: &mut TestAppContext,
) {
    let ways: [(&str, Way); 5] = [
        ("Enter", |app| {
            app.select("C2");
            app.type_text("7");
            app.press("enter");
            app.press("escape");
        }),
        ("Ctrl+Enter", |app| {
            app.select("B1:C1");
            app.type_text("7");
            app.press("ctrl-enter");
            app.press("escape");
        }),
        ("Delete", |app| {
            app.select("C2");
            app.press("delete");
        }),
        ("Insert rows", |app| {
            app.select("A2:XFD2");
            app.dispatch(actions::InsertRows);
        }),
        ("Delete rows", |app| {
            app.select("A2:XFD2");
            app.dispatch(actions::DeleteRows);
        }),
    ];
    for (way, change) in ways {
        let mut app = Harness::open(cx, book_with_an_array());
        let formula = app.input("C1");
        change(&mut app);
        let told = app.notice_texts();
        assert_eq!(told, [t!("notice.array_cells_kept")], "{way}");
        assert_eq!(app.input("C1"), formula, "{way}");
    }
    let spanish = zenkai_i18n::embedded_catalog(Language::Spanish).unwrap();
    assert_eq!(
        spanish.get("notice.array_cells_kept"),
        Some("No puedes cambiar parte de una matriz.")
    );
}

#[gpui_kit::test]
fn a_sheet_name_that_cannot_be_used_is_told_in_the_language_of_the_interface(
    cx: &mut TestAppContext,
) {
    let mut app = open_with_5(cx);
    app.update_in_window(|workspace, window, cx| workspace.add_sheet(window, cx));
    app.settle();
    for (name, notice) in [
        ("a/b", t!("notice.bad_sheet_name")),
        ("Sheet1", t!("notice.sheet_name_taken")),
    ] {
        app.dispatch(actions::RenameSheet);
        app.update_in(|workspace, window, cx| {
            let (input, _) = workspace.rename.as_ref().expect("the name is being typed");
            input
                .clone()
                .update(cx, |state, cx| state.set_value(name, window, cx));
        });
        app.press("enter");
        assert!(app.notice_texts().contains(&notice.to_string()), "{name}");
    }
}

#[gpui_kit::test]
fn ctrl_enter_over_a_whole_array_writes_over_it(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, book_with_an_array());
    app.select("C1:C2");
    app.type_text("7");
    app.press("ctrl-enter");
    assert_eq!([app.input("C1"), app.input("C2")], ["7", "7"]);
}

#[gpui_kit::test]
fn a_text_refused_from_the_bar_goes_on_in_the_cell(cx: &mut TestAppContext) {
    let mut app = open_with_5(cx);
    type_in_the_bar(&mut app, &too_long());
    app.press("enter");
    let typed = app.update(|workspace, cx| typed_in(workspace, cx));
    assert!(typed == Some((CellPos::default(), too_long())));
    assert_eq!(app.input("A1"), "5");
}

#[gpui_kit::test]
fn a_right_click_with_a_refused_text_in_the_bar_opens_no_menu(cx: &mut TestAppContext) {
    let mut app = open_with_5(cx);
    // Only an active window tells the bar that it lost the focus.
    app.update_in_window(|_, window, _| window.activate_window());
    type_in_the_bar(&mut app, &too_long());
    app.press_grid(MouseButton::Right, 1);
    let typed = app.update(|workspace, cx| typed_in(workspace, cx));
    assert!(typed == Some((CellPos::default(), too_long())));
    app.press("escape");
    let typed = app.update(|workspace, cx| typed_in(workspace, cx));
    assert!(typed.is_none());
}

#[gpui_kit::test]
fn a_refused_text_is_in_a_notice_when_the_workbook_is_left(cx: &mut TestAppContext) {
    let mut app = open_with_5(cx);
    type_in_the_cell(&mut app, &too_long());
    app.dispatch(actions::NewWorkbook);
    assert_eq!(app.input("A1"), "");
    assert!(kept_in_a_notice(&mut app, &too_long()));
}

#[gpui_kit::test]
fn a_text_refused_after_other_edits_is_in_a_notice(cx: &mut TestAppContext) {
    let mut app = open_with_5(cx);
    app.update_in_window(|workspace, window, cx| {
        workspace.commit_text(SheetId(0), CellPos::default(), "6".into(), window, cx);
        workspace.commit_text(SheetId(0), CellPos::default(), too_long(), window, cx);
    });
    assert_eq!(app.input("A1"), "6");
    assert!(kept_in_a_notice(&mut app, &too_long()));
}

fn is_dirty(app: &mut Harness<'_>) -> bool {
    app.update(|workspace, _| workspace.documents.active().unwrap().dirty)
}

#[gpui_kit::test]
fn a_refused_edit_leaves_a_clean_workbook_unmodified(cx: &mut TestAppContext) {
    let mut app = open_with_5(cx);
    type_in_the_cell(&mut app, &too_long());
    app.press("enter");
    assert_eq!(app.notice_texts().len(), 1);
    assert!(!is_dirty(&mut app));

    let mut app = Harness::open(cx, book_with_an_array());
    app.select("B1:C1");
    app.type_text("7");
    app.press("ctrl-enter");
    assert_eq!(app.notice_texts().len(), 1);
    assert!(!is_dirty(&mut app));
    app.press("escape");
    app.select("B1");
    app.type_text("7");
    app.press("enter");
    assert!(is_dirty(&mut app));
}

// A typed text is checked before it is queued. These commands are refused by the engine.
fn assert_unmodified_after(cx: &mut TestAppContext, command: impl FnOnce(&mut Harness<'_>)) {
    let mut app = Harness::open(cx, book_with_an_array());
    app.select("C2");
    command(&mut app);
    assert!(!app.notice_texts().is_empty(), "the command is refused");
    assert!(!is_dirty(&mut app));
}

#[gpui_kit::test]
fn a_refused_delete_leaves_a_clean_workbook_unmodified(cx: &mut TestAppContext) {
    assert_unmodified_after(cx, |app| app.press("delete"));
}

#[gpui_kit::test]
fn a_refused_row_insert_leaves_a_clean_workbook_unmodified(cx: &mut TestAppContext) {
    assert_unmodified_after(cx, |app| app.dispatch(actions::InsertRows));
}

#[gpui_kit::test]
fn a_refused_edit_keeps_the_edits_before_it_unsaved(cx: &mut TestAppContext) {
    let write = |app: &mut Harness<'_>, texts: Vec<String>| {
        app.update_in_window(|workspace, window, cx| {
            for text in texts {
                workspace.commit_text(SheetId(0), CellPos::default(), text, window, cx);
            }
        });
    };
    for batches in [
        vec![vec!["6".to_string(), too_long()]],
        vec![vec![too_long(), "6".to_string()]],
        vec![vec!["6".to_string()], vec![too_long()]],
    ] {
        let mut app = open_with_5(cx);
        for texts in batches {
            write(&mut app, texts);
        }
        assert_eq!(app.input("A1"), "6");
        assert!(is_dirty(&mut app));
    }
}

fn refuse(_: &mut Workbook) -> Result<(), EngineError> {
    Err(EngineError::Rejected("refused".to_string()))
}

#[gpui_kit::test]
fn a_value_written_behind_refused_edits_is_unsaved(cx: &mut TestAppContext) {
    for refused in 1..=3 {
        let mut app = open_with_5(cx);
        app.update_in_window(|workspace, window, cx| {
            for _ in 0..refused {
                assert!(workspace.edit(window, cx, refuse));
            }
            assert!(workspace.edit(window, cx, |book| {
                book.set_input(SheetId(0), CellPos::default(), "6")
            }));
        });
        assert_eq!(app.input("A1"), "6");
        assert!(is_dirty(&mut app), "behind {refused}");
    }
}

#[gpui_kit::test]
fn an_edit_the_engine_stopped_in_leaves_the_workbook_modified(cx: &mut TestAppContext) {
    let mut app = open_with_5(cx);
    app.update_in_window(|workspace, window, cx| {
        assert!(workspace.edit(window, cx, |_| panic!("simulated")));
    });
    assert!(is_dirty(&mut app));
}

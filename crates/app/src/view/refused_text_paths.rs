use gpui_kit::TestAppContext;
use zenkai_engine::{Engine, Workbook};
use zenkai_grid::EditMode;
use zenkai_types::{CellPos, SheetId};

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
    let ways: [(&str, Way); 7] = [
        ("Enter", |app| app.press("enter")),
        ("Tab", |app| app.press("tab")),
        ("Ctrl+Enter", |app| app.press("ctrl-enter")),
        ("a click on another cell", |app| app.click_center("grid")),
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
        leave(&mut app);
        let typed = app.update(|workspace, cx| typed_in(workspace, cx));
        assert!(typed == Some((CellPos::default(), text.clone())), "{way}");
        assert_eq!(app.input("A1"), "5", "{way}");
        assert_eq!(sheets(&mut app), 1, "{way}");
        assert!(!app.notice_texts().is_empty(), "{way}");
        app.press("escape");
        assert_eq!(app.input("A1"), "5", "{way}");
    }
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

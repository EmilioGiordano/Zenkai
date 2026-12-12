use gpui_kit::{Action, TestAppContext};
use zenkai_engine::{Engine, Workbook};
use zenkai_types::{CellPos, SheetId};

use super::calm_panels_paths::{focus_grid, pending_review_over, with_a_pending_review};
use super::harness::Harness;
use crate::actions::Replace;

const SHEET: SheetId = SheetId(0);

fn reviewed_inputs(app: &mut Harness<'_>) -> [String; 2] {
    [app.input("A1"), app.input("B1")]
}

fn strings<const N: usize>(expected: [&str; N]) -> [String; N] {
    expected.map(str::to_string)
}

fn reviewing_a_cell(cx: &mut TestAppContext) -> Harness<'_> {
    let mut app = with_a_pending_review(cx);
    app.select("D9");
    app.select("A1");
    focus_grid(&mut app);
    app
}

#[gpui_kit::test]
fn keep_all_on_the_bar_writes_nothing_and_ends_the_review(cx: &mut TestAppContext) {
    let mut app = with_a_pending_review(cx);
    app.click_center("review-keep-all");
    assert_eq!(reviewed_inputs(&mut app), strings(["9", "8"]));
    assert!(app.drawn_bounds("review-keep-all").is_none());
    app.undo();
    assert_eq!(
        reviewed_inputs(&mut app),
        strings(["", ""]),
        "the only step left to undo is the one that wrote the fixture"
    );
}

#[gpui_kit::test]
fn reject_all_on_the_bar_restores_every_cell_in_one_undo_step(cx: &mut TestAppContext) {
    let mut app = with_a_pending_review(cx);
    app.click_center("review-reject-all");
    assert_eq!(reviewed_inputs(&mut app), strings(["1", "2"]));
    assert!(app.drawn_bounds("review-reject-all").is_none());
    app.undo();
    assert_eq!(reviewed_inputs(&mut app), strings(["9", "8"]));
}

#[gpui_kit::test]
fn reject_all_leaves_a_cell_the_user_changed_after_the_agent(cx: &mut TestAppContext) {
    let mut app = pending_review_over(cx, "7");
    app.click_center("review-reject-all");
    assert_eq!(reviewed_inputs(&mut app), strings(["7", "2"]));
    app.undo();
    assert_eq!(reviewed_inputs(&mut app), strings(["7", "8"]));
}

#[gpui_kit::test]
fn keep_on_the_popover_writes_nothing_and_leaves_the_other_cell_pending(cx: &mut TestAppContext) {
    let mut app = reviewing_a_cell(cx);
    app.click_center("review-keep");
    assert_eq!(reviewed_inputs(&mut app), strings(["9", "8"]));
    assert!(
        app.drawn_bounds("review-keep-all").is_some(),
        "B1 is still waiting for the user"
    );
    app.undo();
    assert_eq!(
        reviewed_inputs(&mut app),
        strings(["", ""]),
        "the only step left to undo is the one that wrote the fixture"
    );
}

#[gpui_kit::test]
fn reject_on_the_popover_restores_only_its_cell_in_one_undo_step(cx: &mut TestAppContext) {
    let mut app = reviewing_a_cell(cx);
    app.click_center("review-reject");
    assert_eq!(reviewed_inputs(&mut app), strings(["1", "8"]));
    app.undo();
    assert_eq!(reviewed_inputs(&mut app), strings(["9", "8"]));
}

fn find_and_replace(app: &mut Harness<'_>, query: &str, replacement: &str) {
    app.dispatch(Replace);
    app.update_in(|workspace, window, cx| {
        let bar = workspace
            .documents
            .active()
            .and_then(|document| document.find.as_ref())
            .expect("Find is open");
        bar.input
            .update(cx, |state, cx| state.set_value(query, window, cx));
        if let Some(replace) = &bar.replace {
            replace.update(cx, |state, cx| state.set_value(replacement, window, cx));
        }
    });
    app.settle();
}

fn three_words() -> Workbook {
    let mut book = Workbook::new_empty().unwrap();
    let rows = vec![
        vec!["cat".to_string(), "dog".to_string()],
        vec!["cat".to_string(), String::new()],
    ];
    book.set_inputs(SHEET, CellPos::default(), &rows).unwrap();
    book
}

#[gpui_kit::test]
fn replace_all_writes_every_match_and_undo_restores_them(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, three_words());
    find_and_replace(&mut app, "cat", "fox");
    app.click_center("replace-all");
    assert_eq!(
        [app.input("A1"), app.input("A2"), app.input("B1")],
        strings(["fox", "fox", "dog"])
    );
    // The engine has no batch write: each replaced cell is its own undo entry.
    app.undo();
    app.undo();
    assert_eq!(
        [app.input("A1"), app.input("A2"), app.input("B1")],
        strings(["cat", "cat", "dog"])
    );
}

#[gpui_kit::test]
fn replace_all_without_a_match_writes_nothing(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, three_words());
    find_and_replace(&mut app, "zzz", "fox");
    app.click_center("replace-all");
    assert_eq!(
        [app.input("A1"), app.input("A2"), app.input("B1")],
        strings(["cat", "cat", "dog"])
    );
    let notices = app.notice_texts();
    assert!(
        notices.iter().any(|text| text.contains("zzz")),
        "the refusal names what was searched: {notices:?}"
    );
}

#[gpui_kit::test]
fn enter_in_the_rename_field_writes_the_sheet_name_in_one_undo_step(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, Workbook::new_empty().unwrap());
    app.dispatch(crate::actions::RenameSheet);
    type_into_rename(&mut app, "Budget");
    app.press("enter");
    assert_eq!(sheet_name(&mut app), "Budget");
    assert!(app.update(|workspace, _| workspace.rename.is_none()));
    app.undo();
    assert_eq!(sheet_name(&mut app), "Sheet1");
}

#[gpui_kit::test]
fn enter_on_a_blank_rename_writes_nothing_and_closes_the_bar(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, Workbook::new_empty().unwrap());
    app.dispatch(crate::actions::RenameSheet);
    type_into_rename(&mut app, "   ");
    app.press("enter");
    assert_eq!(sheet_name(&mut app), "Sheet1");
    assert!(app.update(|workspace, _| workspace.rename.is_none()));
}

fn type_into_rename(app: &mut Harness<'_>, name: &str) {
    app.update_in(|workspace, window, cx| {
        let (input, _) = workspace.rename.as_ref().expect("the rename bar is open");
        input.update(cx, |state, cx| state.set_value(name, window, cx));
    });
}

fn sheet_name(app: &mut Harness<'_>) -> String {
    app.update(|workspace, _| {
        let document = workspace.documents.active().expect("a workbook is open");
        document.sheets[0].name.clone()
    })
}

fn numbers_stored_as_text() -> Workbook {
    let rows: Vec<Vec<String>> = vec![vec!["49".to_string()], vec!["30".to_string()]];
    Workbook::from_inputs_with_text(&rows, |_| true).unwrap()
}

fn flags_and_numbers(app: &mut Harness<'_>) -> ([bool; 2], [Option<f64>; 2]) {
    app.with_workbook(|workbook, sheet| {
        let at = |a1: &str| CellPos::parse_a1(a1).unwrap();
        (
            [
                workbook.number_text_flag(sheet, at("A1")),
                workbook.number_text_flag(sheet, at("A2")),
            ],
            [
                workbook.cell(sheet, at("A1")).number,
                workbook.cell(sheet, at("A2")).number,
            ],
        )
    })
}

fn show_cells(app: &mut Harness<'_>) {
    app.update(|workspace, cx| workspace.refresh_cells(cx));
    app.settle();
}

fn open_error_menu(app: &mut Harness<'_>) {
    show_cells(app);
    app.select("A1:A2");
    app.dispatch(crate::actions::OpenErrorOptions);
    assert!(app.drawn_bounds("error-convert").is_some());
}

#[gpui_kit::test]
fn convert_to_number_in_the_menu_converts_the_selection_in_one_undo_step(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, numbers_stored_as_text());
    assert_eq!(
        flags_and_numbers(&mut app),
        ([true, true], [None, None]),
        "both cells start as text"
    );
    open_error_menu(&mut app);
    app.click_center("error-convert");
    assert_eq!(
        flags_and_numbers(&mut app),
        ([false, false], [Some(49.0), Some(30.0)])
    );
    app.undo();
    assert_eq!(flags_and_numbers(&mut app), ([true, true], [None, None]));
}

#[gpui_kit::test]
fn ignore_error_in_the_menu_hides_the_flags_and_keeps_the_text_in_one_undo_step(
    cx: &mut TestAppContext,
) {
    let mut app = Harness::open(cx, numbers_stored_as_text());
    open_error_menu(&mut app);
    app.click_center("error-ignore");
    assert_eq!(flags_and_numbers(&mut app), ([false, false], [None, None]));
    app.undo();
    assert_eq!(flags_and_numbers(&mut app), ([true, true], [None, None]));
}

#[gpui_kit::test]
fn the_error_tag_opens_the_same_menu(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, numbers_stored_as_text());
    show_cells(&mut app);
    app.select("A1:A2");
    app.click_center("error-tag");
    assert!(app.drawn_bounds("error-convert").is_some());
    assert!(app.drawn_bounds("error-ignore").is_some());
}

fn the_menu_refuses_a_read_only_workbook(cx: &mut TestAppContext, command: impl Action) {
    let mut app = Harness::open(cx, numbers_stored_as_text());
    app.update(|workspace, _| {
        workspace
            .documents
            .active_mut()
            .expect("a workbook is open")
            .read_only = true;
    });
    open_error_menu(&mut app);
    app.dispatch(command);
    assert_eq!(flags_and_numbers(&mut app), ([true, true], [None, None]));
    assert!(
        app.notice_texts()
            .contains(&zenkai_i18n::t!("notice.read_only_refused").to_string())
    );
}

#[gpui_kit::test]
fn convert_to_number_writes_nothing_in_a_read_only_workbook(cx: &mut TestAppContext) {
    the_menu_refuses_a_read_only_workbook(cx, crate::actions::ConvertToNumber);
}

#[gpui_kit::test]
fn ignore_error_writes_nothing_in_a_read_only_workbook(cx: &mut TestAppContext) {
    the_menu_refuses_a_read_only_workbook(cx, crate::actions::IgnoreError);
}

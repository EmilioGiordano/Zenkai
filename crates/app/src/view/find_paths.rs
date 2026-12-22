use gpui_kit::{Focusable, TestAppContext};
use zenkai_engine::{Engine, Workbook};
use zenkai_i18n::t;
use zenkai_types::{CellPos, Range, SheetId};

use super::harness::Harness;
use crate::actions;
use crate::find::{FindCombo, Message};

const SHEET: SheetId = SheetId(0);

fn column(values: &[&str]) -> Workbook {
    let mut book = Workbook::new_empty().unwrap();
    let rows: Vec<Vec<String>> = values.iter().map(|value| vec![value.to_string()]).collect();
    book.set_inputs(SHEET, CellPos::default(), &rows).unwrap();
    book
}

fn active(app: &mut Harness<'_>) -> String {
    app.update(|workspace, cx| workspace.grid.read(cx).selection().active.to_string())
}

fn message(app: &mut Harness<'_>) -> Message {
    app.update(|workspace, _| workspace.find_bar().unwrap().message)
}

fn undo_depth(app: &mut Harness<'_>) -> usize {
    app.with_workbook(|workbook, _| workbook.undo_depth())
}

// Ctrl+H, the query typed into Find what and the replacement set in Replace with.
fn open_replace(app: &mut Harness<'_>, query: &str, with: &str) {
    app.dispatch(actions::Replace);
    app.type_text(query);
    let with = with.to_string();
    app.update_in_window(|workspace, window, cx| {
        let replace = workspace.find_bar().unwrap().replace.clone();
        replace.update(cx, |state, cx| state.set_value(with, window, cx));
    });
}

#[gpui_kit::test]
fn enter_in_find_what_selects_the_next_match_after_the_active_cell(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, column(&["North", "South", "north lead", "North"]));
    app.select("A2");
    app.dispatch(actions::Find);
    app.type_text("north");
    app.press("enter");
    assert_eq!(active(&mut app), "A3");
    app.press("enter");
    assert_eq!(active(&mut app), "A4");
    app.press("enter");
    assert_eq!(active(&mut app), "A1");
    app.press("shift-enter");
    assert_eq!(active(&mut app), "A4");
}

#[gpui_kit::test]
fn a_query_found_nowhere_says_so_in_the_bar(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, column(&["North"]));
    app.dispatch(actions::Find);
    app.type_text("zebra");
    app.press("enter");
    assert_eq!(message(&mut app), Message::NotFound);
    assert_eq!(active(&mut app), "A1");
}

#[gpui_kit::test]
fn replace_all_replaces_every_match_and_one_undo_takes_it_back(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, column(&["North", "South", "north lead"]));
    open_replace(&mut app, "north", "Upper");
    app.dispatch(actions::ReplaceAllMatches);
    assert_eq!(app.input("A1"), "Upper");
    assert_eq!(app.input("A3"), "Upper lead");
    assert_eq!(
        message(&mut app),
        Message::Replaced {
            cells: 2,
            skipped: 0
        }
    );
    app.undo();
    assert_eq!(app.input("A1"), "North");
    assert_eq!(app.input("A3"), "north lead");
}

#[gpui_kit::test]
fn replace_all_over_many_cells_is_one_undo_and_one_redo(cx: &mut TestAppContext) {
    let mut book = column(&["north", "x", "north 1", "=\"north\"", "north", "south"]);
    book.set_input(SHEET, CellPos::parse_a1("A7").unwrap(), "north north")
        .unwrap();
    let mut app = Harness::open(cx, book);
    let before = [
        "north",
        "x",
        "north 1",
        "=\"north\"",
        "north",
        "south",
        "north north",
    ];
    let after = ["Up", "x", "Up 1", "=\"Up\"", "Up", "south", "Up Up"];
    let inputs = |app: &mut Harness<'_>| -> Vec<String> {
        (1..=7).map(|row| app.input(&format!("A{row}"))).collect()
    };
    open_replace(&mut app, "north", "Up");
    let depth = undo_depth(&mut app);
    app.dispatch(actions::ReplaceAllMatches);
    assert_eq!(inputs(&mut app), after);
    assert_eq!(undo_depth(&mut app), depth + 1);
    app.undo();
    assert_eq!(inputs(&mut app), before);
    assert_eq!(undo_depth(&mut app), depth);
    app.dispatch(actions::Redo);
    assert_eq!(inputs(&mut app), after);
    assert_eq!(undo_depth(&mut app), depth + 1);
}

#[gpui_kit::test]
fn replace_all_changes_more_than_a_hundred_thousand_cells_in_one_undo_step(
    cx: &mut TestAppContext,
) {
    const CELLS: usize = 100_001;
    let mut app = Harness::open(cx, column(&vec!["North"; CELLS]));
    open_replace(&mut app, "north", "Upper");
    let depth = undo_depth(&mut app);
    app.dispatch(actions::ReplaceAllMatches);
    assert_eq!(
        message(&mut app),
        Message::Replaced {
            cells: CELLS,
            skipped: 0
        }
    );
    let ends = |app: &mut Harness<'_>| [app.input("A1"), app.input("A100001")];
    assert_eq!(ends(&mut app), ["Upper", "Upper"]);
    assert_eq!(undo_depth(&mut app), depth + 1);
    app.undo();
    assert_eq!(ends(&mut app), ["North", "North"]);
    assert_eq!(undo_depth(&mut app), depth);
    app.dispatch(actions::Redo);
    assert_eq!(ends(&mut app), ["Upper", "Upper"]);
}

#[gpui_kit::test]
fn replace_all_over_the_workbook_crosses_sheets_in_one_undo_step(cx: &mut TestAppContext) {
    let mut book = column(&["North"]);
    let second = book.add_sheet().unwrap();
    book.set_input(second, CellPos::parse_a1("B2").unwrap(), "North")
        .unwrap();
    let mut app = Harness::open(cx, book);
    open_replace(&mut app, "north", "Upper");
    app.dispatch(actions::ToggleFindOptions);
    app.update_in_window(|workspace, window, cx| {
        workspace.pick_find_item(FindCombo::Within, 1, window, cx)
    });
    app.dispatch(actions::ReplaceAllMatches);
    let on_second = |app: &mut Harness<'_>| {
        app.with_workbook(|workbook, _| workbook.input(second, CellPos::parse_a1("B2").unwrap()))
    };
    assert_eq!(app.input("A1"), "Upper");
    assert_eq!(on_second(&mut app), "Upper");
    app.undo();
    assert_eq!(app.input("A1"), "North");
    assert_eq!(on_second(&mut app), "North");
}

#[gpui_kit::test]
fn replace_all_keeps_to_a_selection_of_several_cells(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, column(&["north", "north", "north"]));
    app.select("A2:A3");
    open_replace(&mut app, "north", "south");
    app.dispatch(actions::ReplaceAllMatches);
    assert_eq!(app.input("A1"), "north");
    assert_eq!(app.input("A2"), "south");
    assert_eq!(app.input("A3"), "south");
}

#[gpui_kit::test]
fn replace_first_selects_a_match_then_replaces_it_and_moves_on(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, column(&["1001", "North Division", "North lead"]));
    app.select("A1");
    open_replace(&mut app, "north", "Upper");
    let depth = undo_depth(&mut app);
    app.dispatch(actions::ReplaceMatch);
    assert_eq!(active(&mut app), "A2");
    assert_eq!(app.input("A2"), "North Division");
    assert_eq!(undo_depth(&mut app), depth);
    app.dispatch(actions::ReplaceMatch);
    assert_eq!(app.input("A2"), "Upper Division");
    assert_eq!(active(&mut app), "A3");
    app.undo();
    assert_eq!(app.input("A2"), "North Division");
    assert_eq!(app.input("A3"), "North lead");
}

#[gpui_kit::test]
fn a_cancelled_replace_all_writes_nothing_and_leaves_no_undo_step(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, column(&["North"]));
    open_replace(&mut app, "north", "Upper");
    let depth = undo_depth(&mut app);
    app.dispatch_unsettled(actions::ReplaceAllMatches);
    app.dispatch_unsettled(actions::CloseFind);
    app.settle();
    assert_eq!(app.input("A1"), "North");
    assert_eq!(undo_depth(&mut app), depth);
    assert_eq!(message(&mut app), Message::ReplaceCancelled);
    let dirty = app.update(|workspace, _| workspace.documents.active().unwrap().dirty);
    assert!(!dirty);
}

#[gpui_kit::test]
fn a_read_only_workbook_refuses_replace_and_still_finds(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, column(&["South", "North"]));
    app.update(|workspace, _| workspace.documents.active_mut().unwrap().read_only = true);
    open_replace(&mut app, "north", "Upper");
    app.dispatch(actions::ReplaceAllMatches);
    assert_eq!(app.input("A2"), "North");
    assert!(
        app.notice_texts()
            .contains(&t!("notice.read_only_refused").to_string())
    );
    app.dispatch(actions::FindNext);
    assert_eq!(active(&mut app), "A2");
}

#[gpui_kit::test]
fn nothing_to_replace_is_said_in_the_bar_and_marks_nothing_modified(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, column(&["South"]));
    open_replace(&mut app, "north", "Upper");
    app.dispatch(actions::ReplaceAllMatches);
    assert_eq!(message(&mut app), Message::NothingToReplace);
    let dirty = app.update(|workspace, _| workspace.documents.active().unwrap().dirty);
    assert!(!dirty);
}

#[gpui_kit::test]
fn escape_closes_the_bar_and_its_options_are_remembered_on_reopen(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, column(&["North"]));
    app.dispatch(actions::Find);
    app.dispatch(actions::ToggleFindOptions);
    app.update_in_window(|workspace, window, cx| {
        workspace.pick_find_item(FindCombo::Search, 1, window, cx)
    });
    app.dispatch(actions::CloseFind);
    assert!(app.update(|workspace, _| workspace.find_bar().is_none()));
    app.dispatch(actions::Find);
    let (order, row) = app.update(|workspace, _| {
        let bar = workspace.find_bar().unwrap();
        (bar.options.order, bar.row)
    });
    assert_eq!(order, crate::find::SearchOrder::ByColumns);
    assert_eq!(row, crate::find::OptionsRow::Expanded);
}

#[gpui_kit::test]
fn with_a_prompt_open_find_and_replace_change_nothing(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, column(&["North"]));
    let grid = app.update(|workspace, cx| workspace.grid.focus_handle(cx));
    let prompt = app.update(|workspace, _| workspace.prompts.open());
    app.press("ctrl-f");
    app.dispatch(actions::Find);
    app.dispatch(actions::Replace);
    assert!(app.update(|workspace, _| workspace.find_bar().is_none()));
    assert!(app.is_focused(&grid));
    drop(prompt);
    app.dispatch(actions::Replace);
    assert!(app.update(|workspace, _| workspace.find_bar().is_some()));
}

#[gpui_kit::test]
fn replace_all_counts_the_cells_the_engine_refuses_and_writes_the_rest(cx: &mut TestAppContext) {
    // Nested past the engine's formula depth limit inside a formula, plain text elsewhere.
    let deep = format!("{}y{}", "(".repeat(300), ")".repeat(300));
    let mut app = Harness::open(cx, column(&["=1+X", "X", "X again"]));
    open_replace(&mut app, "x", &deep);
    app.dispatch(actions::ReplaceAllMatches);
    assert_eq!(
        message(&mut app),
        Message::Replaced {
            cells: 2,
            skipped: 1
        }
    );
    assert_eq!(app.input("A1"), "=1+X");
    assert_eq!(app.input("A2"), deep);
    assert_eq!(app.input("A3"), format!("{deep} again"));
}

#[gpui_kit::test]
fn a_read_only_workbook_refuses_replace_one_and_writes_nothing(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, column(&["North"]));
    app.update(|workspace, _| workspace.documents.active_mut().unwrap().read_only = true);
    open_replace(&mut app, "north", "Upper");
    let depth = undo_depth(&mut app);
    app.dispatch(actions::ReplaceMatch);
    app.dispatch(actions::ReplaceMatch);
    assert_eq!(app.input("A1"), "North");
    assert_eq!(undo_depth(&mut app), depth);
    assert!(
        app.notice_texts()
            .contains(&t!("notice.read_only_refused").to_string())
    );
}

#[gpui_kit::test]
fn replace_and_replace_all_write_nothing_while_a_replace_is_running(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, column(&["a"]));
    open_replace(&mut app, "a", "aa");
    app.select("A1");
    app.dispatch_unsettled(actions::ReplaceAllMatches);
    app.dispatch_unsettled(actions::ReplaceAllMatches);
    app.dispatch_unsettled(actions::ReplaceMatch);
    app.settle();
    assert_eq!(app.input("A1"), "aa");
    app.undo();
    assert_eq!(app.input("A1"), "a");
}

#[gpui_kit::test]
fn with_a_prompt_open_replace_all_writes_nothing(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, column(&["North"]));
    open_replace(&mut app, "north", "Upper");
    let depth = undo_depth(&mut app);
    let prompt = app.update(|workspace, _| workspace.prompts.open());
    app.dispatch(actions::ReplaceAllMatches);
    app.dispatch(actions::ReplaceMatch);
    drop(prompt);
    assert_eq!(app.input("A1"), "North");
    assert_eq!(undo_depth(&mut app), depth);
}

#[gpui_kit::test]
fn with_format_cells_open_find_and_replace_change_nothing(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, column(&["North"]));
    app.dispatch(actions::FormatCells);
    assert!(app.update(|workspace, _| workspace.format_dialog.is_some()));
    app.dispatch(actions::Find);
    app.dispatch(actions::Replace);
    assert!(app.update(|workspace, _| workspace.find_bar().is_none()));
    assert!(app.update(|workspace, _| workspace.format_dialog.is_some()));
}

fn on_sheet(app: &mut Harness<'_>, sheet: SheetId, a1: &str) -> String {
    let pos = CellPos::parse_a1(a1).unwrap();
    app.with_workbook(|workbook, _| workbook.input(sheet, pos))
}

fn pick(app: &mut Harness<'_>, combo: FindCombo, index: usize) {
    app.update_in_window(|workspace, window, cx| {
        workspace.pick_find_item(combo, index, window, cx)
    });
}

fn field_focused(app: &mut Harness<'_>) -> bool {
    app.update_in(|workspace, window, cx| {
        let input = workspace.find_bar().unwrap().input.clone();
        input.read(cx).focus_handle(cx).is_focused(window)
    })
}

#[gpui_kit::test]
fn going_back_to_within_sheet_after_a_workbook_match_replaces_on_the_sheet_only(
    cx: &mut TestAppContext,
) {
    let mut book = column(&["North"]);
    let second = book.add_sheet().unwrap();
    book.set_input(second, CellPos::parse_a1("B2").unwrap(), "North")
        .unwrap();
    let mut app = Harness::open(cx, book);
    open_replace(&mut app, "north", "Upper");
    app.dispatch(actions::ToggleFindOptions);
    pick(&mut app, FindCombo::Within, 1);
    app.dispatch(actions::FindNext);
    assert_eq!(active(&mut app), "B2");
    pick(&mut app, FindCombo::Within, 0);
    app.dispatch(actions::ReplaceAllMatches);
    assert_eq!(on_sheet(&mut app, second, "B2"), "Upper");
    assert_eq!(on_sheet(&mut app, SHEET, "A1"), "North");
}

#[gpui_kit::test]
fn a_replace_shows_no_calculating_status_beside_the_bar(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, column(&["North"]));
    open_replace(&mut app, "north", "Upper");
    app.dispatch_unsettled(actions::ReplaceAllMatches);
    let busy = app.update(|workspace, _| workspace.busy.clone());
    assert_eq!(busy, None);
    app.settle();
    assert_eq!(app.input("A1"), "Upper");
    assert_eq!(app.update(|workspace, _| workspace.busy.clone()), None);
}

#[gpui_kit::test]
fn find_and_replace_while_a_job_runs_change_nothing_and_keep_the_focus(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, column(&["North", "South"]));
    app.dispatch(actions::Find);
    app.type_text("north");
    app.dispatch_unsettled(actions::FindNext);
    app.update_in(|workspace, window, cx| {
        let close = workspace.find_bar().unwrap().focus.close.clone();
        window.focus(&close, cx);
    });
    app.dispatch_unsettled(actions::Replace);
    app.dispatch_unsettled(actions::Find);
    let (mode, close_focused) = app.update_in(|workspace, window, _| {
        let bar = workspace.find_bar().unwrap();
        (bar.mode, bar.focus.close.is_focused(window))
    });
    assert_eq!(mode, crate::find::Mode::Find);
    assert!(close_focused);
    app.settle();
}

#[gpui_kit::test]
fn a_replace_finished_after_a_tab_switch_leaves_the_new_tab_alone(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, column(&["North", "North", "North"]));
    app.select("A1");
    open_replace(&mut app, "north", "Upper");
    app.dispatch_unsettled(actions::ReplaceMatch);
    app.dispatch_unsettled(actions::NewWorkbook);
    app.settle();
    assert_eq!(active(&mut app), "A1");
    assert!(app.update(|workspace, _| workspace.find_bar().is_none()));
}

#[gpui_kit::test]
fn replace_says_nothing_to_replace_when_nothing_matches_or_after_the_last(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, column(&["South", "North"]));
    app.select("A2");
    open_replace(&mut app, "north", "Upper");
    app.dispatch(actions::ReplaceMatch);
    assert_eq!(app.input("A2"), "Upper");
    assert_eq!(message(&mut app), Message::NothingToReplace);
    app.dispatch(actions::ReplaceMatch);
    assert_eq!(message(&mut app), Message::NothingToReplace);
}

#[gpui_kit::test]
fn a_refused_replace_keeps_the_cell_and_says_why(cx: &mut TestAppContext) {
    // Nested past the engine's formula depth limit inside a formula.
    let deep = format!("{}y{}", "(".repeat(300), ")".repeat(300));
    let mut app = Harness::open(cx, column(&["=1+X", "X"]));
    app.select("A1");
    open_replace(&mut app, "x", &deep);
    let notices = app.notice_texts().len();
    app.dispatch(actions::ReplaceMatch);
    assert_eq!(app.input("A1"), "=1+X");
    assert!(app.notice_texts().len() > notices);
}

fn formatted(input: &str, code: &str) -> Workbook {
    let mut book = column(&[input]);
    book.set_number_format(SHEET, Range::single(CellPos::default()), code)
        .unwrap();
    book
}

fn number(app: &mut Harness<'_>) -> Option<f64> {
    app.with_workbook(|workbook, _| workbook.cell(SHEET, CellPos::default()).number)
}

#[gpui_kit::test]
fn both_replace_buttons_keep_the_day_the_time_and_the_format_of_a_date(cx: &mut TestAppContext) {
    // 1 February 2026 at 18:00, shown with the day first.
    let mut app = Harness::open(cx, formatted("46054.75", "dd/mm/yyyy"));
    open_replace(&mut app, "2026", "2025");
    app.dispatch(actions::ReplaceAllMatches);
    assert_eq!(number(&mut app), Some(45_689.75));
    app.undo();
    assert_eq!(number(&mut app), Some(46_054.75));
    app.dispatch(actions::ReplaceMatch);
    assert_eq!(number(&mut app), Some(45_689.75));
    let format = app.with_workbook(|workbook, _| {
        let cell = workbook.cell(SHEET, CellPos::default());
        cell.style.num_fmt
    });
    assert_eq!(format, "dd/mm/yyyy");
}

#[gpui_kit::test]
fn replacing_a_time_says_the_cell_was_skipped(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, formatted("0.75", "hh:mm"));
    open_replace(&mut app, ":00:00", ":30:00");
    app.dispatch(actions::ReplaceAllMatches);
    assert_eq!(
        message(&mut app),
        Message::Replaced {
            cells: 0,
            skipped: 1
        }
    );
    app.dispatch(actions::ReplaceMatch);
    assert!(
        app.notice_texts()
            .contains(&t!("find.skipped", count = 1usize))
    );
    assert_eq!(number(&mut app), Some(0.75));
}

#[gpui_kit::test]
fn a_click_outside_an_open_list_only_closes_it(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, column(&["North"]));
    app.dispatch(actions::Find);
    app.dispatch(actions::ToggleFindOptions);
    app.mouse_down_center("find-within");
    let open =
        |app: &mut Harness<'_>| app.update(|workspace, _| workspace.find_bar().unwrap().open_list);
    assert!(open(&mut app).is_some());
    app.mouse_down_center("find-search");
    assert_eq!(open(&mut app), None);
}

#[gpui_kit::test]
fn with_goal_seek_open_find_changes_nothing(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, column(&["1", "=A1*2"]));
    app.select("A2");
    app.dispatch(actions::GoalSeek);
    app.dispatch(actions::Find);
    app.dispatch(actions::Replace);
    assert!(app.update(|workspace, _| workspace.find_bar().is_none()));
}

#[gpui_kit::test]
fn clearing_find_what_asks_for_a_query_again(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, column(&["North"]));
    app.dispatch(actions::Find);
    app.type_text("zebra");
    app.press("enter");
    assert_eq!(message(&mut app), Message::NotFound);
    app.press("secondary-a");
    app.press("backspace");
    assert_eq!(message(&mut app), Message::None);
    app.type_text("north");
    app.press("enter");
    app.press("secondary-a");
    app.press("backspace");
    assert!(app.update(|workspace, _| workspace.find_bar().unwrap().results.is_none()));
}

#[gpui_kit::test]
fn a_cancel_before_the_busy_state_returns_to_find_what(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, column(&["North"]));
    open_replace(&mut app, "north", "Upper");
    app.update_in(|workspace, window, cx| {
        let button = workspace.find_bar().unwrap().focus.replace_all.clone();
        window.focus(&button, cx);
    });
    app.dispatch_unsettled(actions::ReplaceAllMatches);
    app.dispatch_unsettled(actions::CloseFind);
    app.settle();
    assert_eq!(message(&mut app), Message::ReplaceCancelled);
    assert!(field_focused(&mut app));
    let (cursor, end) = app.update(|workspace, cx| {
        let input = workspace.find_bar().unwrap().input.read(cx);
        (input.cursor(), input.value().len())
    });
    assert_eq!(cursor, end);
}

#[gpui_kit::test]
fn options_stay_as_they_are_while_a_job_runs(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, column(&["North"]));
    open_replace(&mut app, "north", "Upper");
    app.dispatch(actions::ToggleFindOptions);
    let before = app.update(|workspace, _| workspace.find_bar().unwrap().options);
    app.dispatch_unsettled(actions::ReplaceAllMatches);
    app.update_in(|workspace, window, cx| {
        workspace.toggle_find_case(cx);
        workspace.toggle_find_extent(cx);
        workspace.toggle_find_list(FindCombo::Within, window, cx);
        workspace.pick_find_item(FindCombo::Within, 1, window, cx);
        workspace.toggle_find_options(window, cx);
    });
    let (options, list, row) = app.update(|workspace, _| {
        let bar = workspace.find_bar().unwrap();
        (bar.options, bar.open_list, bar.row)
    });
    assert_eq!(options, before);
    assert_eq!(list, None);
    assert_eq!(row, crate::find::OptionsRow::Expanded);
    app.settle();
}

#[gpui_kit::test]
fn enter_in_replace_with_finds_the_next_match_and_writes_nothing(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, column(&["South", "North"]));
    app.select("A1");
    open_replace(&mut app, "north", "Upper");
    app.update_in_window(|workspace, window, cx| {
        let replace = workspace.find_bar().unwrap().replace.clone();
        replace.update(cx, |state, cx| state.focus(window, cx));
    });
    app.press("enter");
    assert_eq!(active(&mut app), "A2");
    assert_eq!(app.input("A2"), "North");
}

#[gpui_kit::test]
fn find_next_over_the_workbook_crosses_to_the_next_sheet(cx: &mut TestAppContext) {
    let mut book = column(&["North"]);
    let second = book.add_sheet().unwrap();
    book.set_input(second, CellPos::parse_a1("C3").unwrap(), "North")
        .unwrap();
    let mut app = Harness::open(cx, book);
    app.dispatch(actions::Find);
    app.type_text("north");
    app.dispatch(actions::ToggleFindOptions);
    pick(&mut app, FindCombo::Within, 1);
    app.dispatch(actions::FindNext);
    let sheet = app.update(|workspace, _| workspace.documents.active().unwrap().sheet);
    assert_eq!(sheet, second);
    assert_eq!(active(&mut app), "C3");
    app.dispatch(actions::FindNext);
    let sheet = app.update(|workspace, _| workspace.documents.active().unwrap().sheet);
    assert_eq!(sheet, SHEET);
    assert_eq!(active(&mut app), "A1");
}

#[gpui_kit::test]
fn escape_closes_an_open_list_then_cancels_a_job_then_the_bar(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, column(&["North"]));
    open_replace(&mut app, "north", "Upper");
    app.dispatch(actions::ToggleFindOptions);
    app.update_in_window(|workspace, window, cx| {
        workspace.toggle_find_list(FindCombo::Within, window, cx)
    });
    app.dispatch(actions::CloseFind);
    let bar_open =
        |app: &mut Harness<'_>| app.update(|workspace, _| workspace.find_bar().is_some());
    assert!(bar_open(&mut app));
    assert!(app.update(|workspace, _| workspace.find_bar().unwrap().open_list.is_none()));
    app.dispatch_unsettled(actions::ReplaceAllMatches);
    app.dispatch_unsettled(actions::CloseFind);
    app.settle();
    assert!(bar_open(&mut app));
    assert_eq!(app.input("A1"), "North");
    app.dispatch(actions::CloseFind);
    assert!(!bar_open(&mut app));
}

#[gpui_kit::test]
fn tab_walks_the_bar_and_wraps(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, column(&["North"]));
    app.dispatch(actions::Find);
    app.type_text("north");
    app.press("tab");
    let options = app.update(|workspace, _| workspace.find_bar().unwrap().focus.options.clone());
    assert!(app.is_focused(&options));
    app.press("tab");
    let all = app.update(|workspace, _| workspace.find_bar().unwrap().focus.find_all.clone());
    assert!(app.is_focused(&all));
    app.press("tab");
    let next = app.update(|workspace, _| workspace.find_bar().unwrap().focus.find_next.clone());
    assert!(app.is_focused(&next));
    app.press("tab");
    let close = app.update(|workspace, _| workspace.find_bar().unwrap().focus.close.clone());
    assert!(app.is_focused(&close));
    app.press("tab");
    assert!(field_focused(&mut app));
    app.press("shift-tab");
    assert!(app.is_focused(&close));
}

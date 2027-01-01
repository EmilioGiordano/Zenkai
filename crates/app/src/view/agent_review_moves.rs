// Issue 795: the changes of an agent that wait for the user follow their cells, and a reject that
// cannot run keeps them.
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use gpui_kit::{Action, ClipboardItem, Context, TestAppContext, Window};
use zenkai_agent::tools::{self, ToolCall, ToolRequest, WriteCells, WriteRequest, plan_write};
use zenkai_engine::{Engine, Workbook};
use zenkai_i18n::t;
use zenkai_types::{CellPos, Range, SheetId, ShownValues};

use super::agent_calls::{Change, Decision};
use super::calm_panels_paths::focus_grid;
use super::calm_panels_writes::find_and_replace;
use super::error_convert::{Conversion, ConversionPhase, ConversionSlot, ScanKind};
use super::goal_seek::Session;
use super::harness::Harness;
use super::text_columns::Step;
use super::text_columns_paths::{open_wizard, to_step};
use super::{Severity, Workspace};
use crate::actions::{
    ApplyFillSeries, ApplyGoalSeek, ApplyPasteSpecial, ApplyRemoveDuplicates, CloseGoalSeek,
    ConfirmFillSeries, Copy, Cut, DeleteRows, DeleteSheet, DuplicateSheet, FillDown, FillSeries,
    GoalSeek, InsertColumns, InsertRows, KeepAgentChange, MoveSheetRight, NewSheet,
    NextAgentChange, Paste, PasteSpecial, Redo, RejectAgentChange, RejectAllAgentChanges,
    RemoveDuplicates, RenameSheet, SortDescending, TextToColumnsFinish,
};
use crate::agent_review::Review;

pub(super) const SHEET: SheetId = SheetId(0);
const STILL_CALCULATING: &str = "Still calculating, try again in a moment.";

pub(super) fn at(a1: &str) -> CellPos {
    CellPos::parse_a1(a1).unwrap()
}

fn column(cells: &[&str]) -> Vec<Vec<String>> {
    cells.iter().map(|text| vec![(*text).to_string()]).collect()
}

fn one_two_three() -> Workbook {
    let mut book = Workbook::new_empty().unwrap();
    book.set_inputs(SHEET, at("A1"), &column(&["1", "2", "3"]))
        .unwrap();
    book
}

// The app with `book` open and the calls of `writes` agent writes still to come.
pub(super) fn opened(
    cx: &mut TestAppContext,
    book: Workbook,
    writes: usize,
) -> (Harness<'_>, Vec<ToolCall>) {
    // The engine runs its edits on a thread of its own and wakes the waiting task from there.
    cx.executor().allow_parking();
    let (endpoint, calls) = tools::channel();
    let received = (0..writes)
        .map(|_| {
            let endpoint = endpoint.clone();
            cx.executor()
                .spawn(async move { endpoint.call(ToolRequest::ListWorkbooks).await })
                .detach();
            cx.run_until_parked();
            calls.try_recv().expect("the call reached the app")
        })
        .collect();
    (Harness::open(cx, book), received)
}

pub(super) fn agent_writes(
    app: &mut Harness<'_>,
    call: ToolCall,
    sheet: &str,
    start: &str,
    cells: &[&str],
) {
    agent_asks(app, call, sheet, start, cells);
    app.click_center("agent-allow");
}

pub(super) fn agent_asks(
    app: &mut Harness<'_>,
    call: ToolCall,
    sheet: &str,
    start: &str,
    cells: &[&str],
) {
    let (sheet, start, rows) = (sheet.to_string(), start.to_string(), column(cells));
    app.update_in(|workspace, window, cx| {
        let document = workspace.documents.active().expect("a workbook is open");
        let (id, generation) = (document.id, document.generation());
        let request = WriteRequest::WriteCells(WriteCells {
            workbook: id,
            sheet,
            start,
            rows,
        });
        let plan = plan_write(&request, &document.sheets).expect("a valid write");
        let place = document.place_of(plan.sheet());
        let change = Change::Write {
            plan,
            place,
            id,
            generation,
        };
        workspace.ask_for_approval(call, change, window, cx);
    });
    app.settle();
}

// An edit that holds the workbook until the test settles, so what comes next waits for it in
// one batch.
fn edit_running(app: &mut Harness<'_>) {
    let started = app.update_in(|workspace, window, cx| workspace.edit(window, cx, |_| Ok(())));
    assert!(started);
}

fn select_unsettled(app: &mut Harness<'_>, start: &str, end: &str) {
    let (start, end) = (at(start), at(end));
    app.update_in(|workspace, _, cx| {
        let grid = workspace.grid.clone();
        grid.update(cx, |grid, cx| grid.select(start, end, cx));
    });
}

pub(super) fn marked(app: &mut Harness<'_>) -> Vec<String> {
    let marks = app.update(|workspace, _| {
        let document = workspace.documents.active().unwrap();
        document.review.marks(document.sheet)
    });
    let mut cells: Vec<String> = marks.into_iter().map(|pos| pos.to_string()).collect();
    cells.sort();
    cells
}

// A5 held `a`, an agent wrote `x` over it, and the insert of a row above waits in a batch.
fn an_insert_waiting_above_a_write(
    cx: &mut TestAppContext,
    writes: usize,
) -> (Harness<'_>, Vec<ToolCall>) {
    let mut book = Workbook::new_empty().unwrap();
    book.set_input(SHEET, at("A5"), "a").unwrap();
    let (mut app, mut calls) = opened(cx, book, writes);
    agent_writes(&mut app, calls.remove(0), "Sheet1", "A5", &["x"]);
    assert_eq!(marked(&mut app), ["A5"]);
    if let Some(call) = calls.pop() {
        agent_asks(&mut app, call, "Sheet1", "A5", &["x"]);
    }
    edit_running(&mut app);
    select_unsettled(&mut app, "A1", "XFD1");
    app.dispatch_unsettled(InsertRows);
    (app, calls)
}

// A1:A3 held 1, 2 and 3, and an agent wrote 0 in each.
fn zeros_over_one_two_three(cx: &mut TestAppContext) -> Harness<'_> {
    let (mut app, mut calls) = opened(cx, one_two_three(), 1);
    agent_writes(&mut app, calls.remove(0), "Sheet1", "A1", &["0", "0", "0"]);
    assert_eq!(pending(&mut app), 3);
    app
}

fn pending(app: &mut Harness<'_>) -> usize {
    app.update(|workspace, _| {
        let review = &workspace.documents.active().unwrap().review;
        review.current().map_or(0, |batch| batch.cells().len())
    })
}

// Whether the app told that `count` changes stay as the agent left them.
fn says_kept(app: &mut Harness<'_>, count: usize) -> bool {
    let text = t!("notice.agent_changes_kept", count = count).to_string();
    app.notice_severity(&text) == Some(Severity::Info)
}

pub(super) fn reject_all(app: &mut Harness<'_>) {
    app.update_in_window(|workspace, window, cx| workspace.reject_all_review(window, cx));
}

pub(super) fn inputs<const N: usize>(app: &mut Harness<'_>, cells: [&str; N]) -> [String; N] {
    cells.map(|a1| app.input(a1))
}

fn undo_depth(app: &mut Harness<'_>) -> usize {
    app.with_workbook(|workbook, _| workbook.undo_depth())
}

#[gpui_kit::test]
fn a_change_follows_its_cell_when_rows_are_inserted(cx: &mut TestAppContext) {
    let mut app = zeros_over_one_two_three(cx);
    app.select("A1:XFD1");
    app.dispatch(InsertRows);
    assert_eq!(pending(&mut app), 3);
    app.click_center("review-reject-all");
    assert_eq!(
        inputs(&mut app, ["A1", "A2", "A3", "A4"]),
        ["", "1", "2", "3"]
    );
    assert!(app.drawn_bounds("review-reject-all").is_none());
}

#[gpui_kit::test]
fn a_change_follows_its_cell_through_inserts_in_several_areas(cx: &mut TestAppContext) {
    let mut app = zeros_over_one_two_three(cx);
    app.select_areas(&["A1:XFD1", "A3:XFD3"]);
    app.dispatch(InsertRows);
    app.select("A1:A1048576");
    app.dispatch(InsertColumns);
    reject_all(&mut app);
    assert_eq!(
        inputs(&mut app, ["B1", "B2", "B3", "B4", "B5"]),
        ["", "1", "2", "", "3"]
    );
    assert_eq!(pending(&mut app), 0);
}

#[gpui_kit::test]
fn a_deleted_cell_leaves_the_review_and_undo_brings_back_what_the_agent_wrote(
    cx: &mut TestAppContext,
) {
    let mut app = zeros_over_one_two_three(cx);
    app.select("A2:XFD2");
    app.dispatch(DeleteRows);
    assert_eq!(pending(&mut app), 2);
    assert!(!says_kept(&mut app, 1));
    app.undo();
    assert_eq!(pending(&mut app), 2);
    reject_all(&mut app);
    assert_eq!(inputs(&mut app, ["A1", "A2", "A3"]), ["1", "0", "3"]);
}

#[gpui_kit::test]
fn a_change_follows_the_undo_and_the_redo_of_an_insert(cx: &mut TestAppContext) {
    let mut app = zeros_over_one_two_three(cx);
    app.select("A1:XFD1");
    app.dispatch(InsertRows);
    app.undo();
    assert_eq!(pending(&mut app), 3);
    app.dispatch(Redo);
    assert_eq!(pending(&mut app), 3);
    app.undo();
    reject_all(&mut app);
    assert_eq!(inputs(&mut app, ["A1", "A2", "A3"]), ["1", "2", "3"]);
}

#[gpui_kit::test]
fn undoing_the_agent_write_after_an_insert_ends_the_review(cx: &mut TestAppContext) {
    let mut app = zeros_over_one_two_three(cx);
    app.select("A1:XFD1");
    app.dispatch(InsertRows);
    app.undo();
    app.undo();
    assert_eq!(inputs(&mut app, ["A1", "A2", "A3"]), ["1", "2", "3"]);
    assert_eq!(pending(&mut app), 0);
    app.dispatch(Redo);
    assert_eq!(inputs(&mut app, ["A1", "A2", "A3"]), ["0", "0", "0"]);
    assert_eq!(pending(&mut app), 0);
}

#[gpui_kit::test]
fn a_reject_after_an_insert_is_undone_and_redone(cx: &mut TestAppContext) {
    let mut app = zeros_over_one_two_three(cx);
    app.select("A1:XFD1");
    app.dispatch(InsertRows);
    reject_all(&mut app);
    app.undo();
    assert_eq!(inputs(&mut app, ["A2", "A3", "A4"]), ["0", "0", "0"]);
    app.dispatch(Redo);
    assert_eq!(inputs(&mut app, ["A2", "A3", "A4"]), ["1", "2", "3"]);
    assert_eq!(pending(&mut app), 0);
}

#[gpui_kit::test]
fn a_formula_comes_back_reading_the_cells_that_moved(cx: &mut TestAppContext) {
    let mut book = one_two_three();
    book.set_input(SHEET, at("B2"), "=SUM(A1:A3)*A2").unwrap();
    let (mut app, mut calls) = opened(cx, book, 1);
    agent_writes(&mut app, calls.remove(0), "Sheet1", "B2", &["=A3+1"]);
    app.select("A2:XFD2");
    app.dispatch(InsertRows);
    assert_eq!(app.input("B3"), "=A4+1");
    assert_eq!(pending(&mut app), 1);
    reject_all(&mut app);
    assert_eq!(app.input("B3"), "=SUM(A1:A4)*A3");
}

// Sheet2 held `a` where the agent wrote `x`, which Sheet3 holds in the same cell.
fn a_write_in_the_second_sheet(cx: &mut TestAppContext) -> Harness<'_> {
    let mut book = one_two_three();
    for (sheet, text) in [(1, "a"), (2, "x")] {
        book.add_sheet().unwrap();
        book.set_input(SheetId(sheet), at("A1"), text).unwrap();
    }
    let (mut app, mut calls) = opened(cx, book, 1);
    agent_writes(&mut app, calls.remove(0), "Sheet2", "A1", &["x"]);
    app
}

fn show_sheet(app: &mut Harness<'_>, name: &str) {
    let sheets = app.with_workbook(|workbook, _| workbook.sheets());
    let sheet = sheets.iter().find(|sheet| sheet.name == name).unwrap().id;
    let shown =
        app.update_in_window(|workspace, window, cx| workspace.show_sheet(sheet, window, cx));
    assert!(shown);
}

fn first_cells(app: &mut Harness<'_>) -> Vec<(String, String)> {
    app.with_workbook(|workbook, _| {
        let sheets = workbook.sheets();
        sheets
            .iter()
            .map(|sheet| (sheet.name.clone(), workbook.input(sheet.id, at("A1"))))
            .collect()
    })
}

fn named(cells: &[(&str, &str)]) -> Vec<(String, String)> {
    cells
        .iter()
        .map(|(sheet, text)| ((*sheet).to_string(), (*text).to_string()))
        .collect()
}

#[gpui_kit::test]
fn a_change_stays_in_its_sheet_when_another_is_deleted(cx: &mut TestAppContext) {
    let mut app = a_write_in_the_second_sheet(cx);
    app.dispatch(DeleteSheet);
    app.answer_prompt(t!("button.delete"));
    assert_eq!(pending(&mut app), 1);
    reject_all(&mut app);
    assert_eq!(
        first_cells(&mut app),
        named(&[("Sheet2", "a"), ("Sheet3", "x")])
    );
}

#[gpui_kit::test]
fn a_change_stays_in_its_sheet_when_sheets_are_added_moved_copied_and_renamed(
    cx: &mut TestAppContext,
) {
    let mut app = a_write_in_the_second_sheet(cx);
    app.dispatch(NewSheet);
    show_sheet(&mut app, "Sheet1");
    app.dispatch(DuplicateSheet);
    show_sheet(&mut app, "Sheet2");
    app.dispatch(RenameSheet);
    app.update_in(|workspace, window, cx| {
        let (input, _) = workspace.rename.as_ref().expect("the name is being typed");
        input
            .clone()
            .update(cx, |state, cx| state.set_value("Costs", window, cx));
    });
    app.press("enter");
    app.dispatch(MoveSheetRight);
    assert_eq!(pending(&mut app), 1);
    let sheet_name = app.update(|workspace, _| {
        let review = &workspace.documents.active().unwrap().review;
        review.current().map(|batch| batch.sheet_name.clone())
    });
    assert_eq!(sheet_name.as_deref(), Some("Costs"));
    reject_all(&mut app);
    let cells = first_cells(&mut app);
    let names: Vec<&str> = cells.iter().map(|(sheet, _)| sheet.as_str()).collect();
    assert_eq!(names[2..], ["Sheet3", "Costs", "Sheet4"]);
    assert_eq!(cells[3].1, "a");
    assert_eq!(cells[2].1, "x");
}

#[gpui_kit::test]
fn the_changes_of_a_deleted_sheet_leave_even_if_undo_brings_it_back(cx: &mut TestAppContext) {
    let mut app = a_write_in_the_second_sheet(cx);
    show_sheet(&mut app, "Sheet2");
    app.dispatch(DeleteSheet);
    app.answer_prompt(t!("button.delete"));
    assert_eq!(pending(&mut app), 0);
    app.undo();
    assert_eq!(pending(&mut app), 0);
    assert_eq!(first_cells(&mut app)[1].1, "x");
}

#[gpui_kit::test]
fn sorted_cells_leave_the_review(cx: &mut TestAppContext) {
    let mut book = one_two_three();
    book.set_inputs(SHEET, at("B1"), &column(&["7", "8", "9"]))
        .unwrap();
    let (mut app, mut calls) = opened(cx, book, 1);
    agent_writes(
        &mut app,
        calls.remove(0),
        "Sheet1",
        "A1",
        &["0", "0", "0", "0"],
    );
    app.select("A1:B3");
    app.update_in_window(|workspace, _, cx| {
        workspace
            .grid
            .update(cx, |grid, cx| grid.select(at("B1"), at("A3"), cx))
    });
    app.dispatch(SortDescending);
    assert_eq!(inputs(&mut app, ["B1", "B2", "B3"]), ["9", "8", "7"]);
    assert_eq!(pending(&mut app), 1, "A4 was not sorted");
    assert!(says_kept(&mut app, 3));
    reject_all(&mut app);
    assert_eq!(
        inputs(&mut app, ["A1", "A2", "A3", "A4"]),
        ["0", "0", "0", ""]
    );
}

#[gpui_kit::test]
fn cut_and_pasted_cells_leave_the_review(cx: &mut TestAppContext) {
    let mut app = zeros_over_one_two_three(cx);
    app.select("A1");
    app.dispatch(Cut);
    app.select("A3");
    app.dispatch(Paste);
    assert_eq!(pending(&mut app), 1);
    assert!(says_kept(&mut app, 1));
    reject_all(&mut app);
    assert_eq!(inputs(&mut app, ["A1", "A2", "A3"]), ["", "2", "0"]);
}

#[gpui_kit::test]
fn duplicate_rows_removed_leave_the_review(cx: &mut TestAppContext) {
    let (mut app, mut calls) = opened(cx, one_two_three(), 1);
    let zeros = ["0", "0", "0", "", "7"];
    agent_writes(&mut app, calls.remove(0), "Sheet1", "A1", &zeros);
    assert_eq!(pending(&mut app), 4);
    app.select("A1:A3");
    app.dispatch(RemoveDuplicates);
    app.update_in(|workspace, window, cx| workspace.click_duplicate_headers(false, window, cx));
    app.dispatch(ApplyRemoveDuplicates);
    assert_eq!(pending(&mut app), 1);
    assert!(says_kept(&mut app, 3));
    reject_all(&mut app);
    assert_eq!(
        inputs(&mut app, ["A1", "A2", "A3", "A5"]),
        ["0", "", "", ""]
    );
}

#[gpui_kit::test]
fn a_cell_split_into_columns_leaves_the_review(cx: &mut TestAppContext) {
    let (mut app, mut calls) = opened(cx, one_two_three(), 1);
    let texts = ["a,b", "c", "d"];
    agent_writes(&mut app, calls.remove(0), "Sheet1", "A1", &texts);
    open_wizard(&mut app, "A1:A2");
    to_step(&mut app, Step::Three);
    app.dispatch(TextToColumnsFinish);
    assert_eq!(pending(&mut app), 2);
    reject_all(&mut app);
    assert_eq!(
        inputs(&mut app, ["A1", "B1", "A2", "A3"]),
        ["a", "b", "2", "3"]
    );
}

#[gpui_kit::test]
fn a_formula_that_cannot_be_followed_leaves_the_review_and_the_app_says_so(
    cx: &mut TestAppContext,
) {
    let mut book = one_two_three();
    book.set_input(SHEET, at("B1"), "=SUM(A1:A3)").unwrap();
    let (mut app, mut calls) = opened(cx, book, 1);
    agent_writes(&mut app, calls.remove(0), "Sheet1", "B1", &["0", "0"]);
    app.select("A3:XFD3");
    app.dispatch(DeleteRows);
    assert_eq!(pending(&mut app), 1);
    assert!(says_kept(&mut app, 1));
    reject_all(&mut app);
    assert_eq!(inputs(&mut app, ["B1", "B2"]), ["0", ""]);
}

#[gpui_kit::test]
fn replaced_cells_leave_the_review(cx: &mut TestAppContext) {
    let (mut app, mut calls) = opened(cx, one_two_three(), 1);
    agent_writes(
        &mut app,
        calls.remove(0),
        "Sheet1",
        "A1",
        &["cat", "dog", "cat"],
    );
    find_and_replace(&mut app, "cat", "fox");
    app.click_center("find-replace-all");
    assert_eq!(pending(&mut app), 1);
    reject_all(&mut app);
    assert_eq!(inputs(&mut app, ["A1", "A2", "A3"]), ["fox", "2", "fox"]);
}

// Find and Replace stays open after it writes, and its field keeps the keyboard.
#[gpui_kit::test]
fn the_review_buttons_work_while_find_is_open(cx: &mut TestAppContext) {
    let mut app = zeros_over_one_two_three(cx);
    app.select("A1");
    find_and_replace(&mut app, "none", "x");
    app.click_center("review-reject");
    assert_eq!(pending(&mut app), 2);
    app.click_center("review-next");
    app.click_center("review-keep");
    assert_eq!(pending(&mut app), 1);
    app.click_center("review-reject-all");
    assert_eq!(pending(&mut app), 0);
    assert_eq!(inputs(&mut app, ["A1", "A2", "A3"]), ["1", "0", "3"]);
    assert!(app.update(|workspace, _| workspace.find_bar().is_some()));
}

#[gpui_kit::test]
fn a_reject_while_a_cell_is_edited_keeps_the_review_and_says_why(cx: &mut TestAppContext) {
    let mut app = zeros_over_one_two_three(cx);
    app.select("C1");
    focus_grid(&mut app);
    app.press("f2");
    app.type_text("draft");
    let refused = t!("notice.review_while_typing");
    app.click_center("review-reject-all");
    assert_eq!(app.notice_severity(refused), Some(Severity::Warning));
    assert_eq!(pending(&mut app), 3);
    app.press("enter");
    assert_eq!(app.input("C1"), "draft");
    app.click_center("review-reject-all");
    assert_eq!(inputs(&mut app, ["A1", "A2", "A3"]), ["1", "2", "3"]);
}

#[gpui_kit::test]
fn keeping_a_formula_keeps_what_it_spills_when_the_rest_is_rejected(cx: &mut TestAppContext) {
    let (mut app, mut calls) = opened(cx, one_two_three(), 1);
    let written = ["=SEQUENCE(3,1,5)", "", "", "x"];
    agent_writes(&mut app, calls.remove(0), "Sheet1", "A1", &written);
    assert_eq!(marked(&mut app), ["A1", "A2", "A3", "A4"]);
    app.select("A1");
    app.dispatch(KeepAgentChange);
    assert_eq!(marked(&mut app), ["A4"]);
    app.dispatch(RejectAllAgentChanges);
    let shown = ["A1", "A2", "A3", "A4"]
        .map(|a1| app.with_workbook(|book, _| book.cell(SHEET, at(a1)).text));
    assert_eq!(shown, ["5", "6", "7", ""]);
    assert!(marked(&mut app).is_empty());
}

fn assert_the_next_change_follows_the_group(cx: &mut TestAppContext, leave: impl Action) {
    let (mut app, mut calls) = opened(cx, one_two_three(), 1);
    let written = ["=SEQUENCE(3,1,5)", "", "", "x", "y", "z"];
    agent_writes(&mut app, calls.remove(0), "Sheet1", "A1", &written);
    app.select("A3");
    app.dispatch(leave);
    assert_eq!(marked(&mut app), ["A4", "A5", "A6"]);
    app.dispatch(NextAgentChange);
    let active = app.update(|workspace, cx| workspace.grid.read(cx).selection().active);
    assert_eq!(active, at("A4"));
}

#[gpui_kit::test]
fn after_a_formula_is_kept_the_next_change_is_the_one_below_its_cells(cx: &mut TestAppContext) {
    assert_the_next_change_follows_the_group(cx, KeepAgentChange);
}

#[gpui_kit::test]
fn after_a_formula_is_rejected_the_next_change_is_the_one_below_its_cells(cx: &mut TestAppContext) {
    assert_the_next_change_follows_the_group(cx, RejectAgentChange);
}

#[gpui_kit::test]
fn rejecting_a_cell_under_a_spill_rejects_its_formula(cx: &mut TestAppContext) {
    let (mut app, mut calls) = opened(cx, one_two_three(), 1);
    let written = ["=SEQUENCE(3,1,5)", "", ""];
    agent_writes(&mut app, calls.remove(0), "Sheet1", "A1", &written);
    app.select("A2");
    app.dispatch(RejectAgentChange);
    assert_eq!(inputs(&mut app, ["A1", "A2", "A3"]), ["1", "2", "3"]);
    assert!(marked(&mut app).is_empty());
    app.undo();
    assert_eq!(app.input("A1"), "=SEQUENCE(3,1,5)");
}

#[gpui_kit::test]
fn an_array_formula_an_agent_wrote_over_twice_is_rejected_whole(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("array.xlsx");
    let mut file = rust_xlsxwriter::Workbook::new();
    let sheet = file.add_worksheet();
    sheet.write_array_formula(0, 0, 1, 0, "{=D1:D2*2}").unwrap();
    sheet.write_number(0, 3, 1).unwrap();
    sheet.write_number(1, 3, 2).unwrap();
    file.save(&path).unwrap();
    let book = zenkai_engine::open_xlsx(&path).unwrap().workbook;
    let (mut app, mut calls) = opened(cx, book, 2);
    let array = inputs(&mut app, ["A1", "A2"]);
    agent_writes(&mut app, calls.remove(0), "Sheet1", "A1", &["x", "x"]);
    agent_writes(&mut app, calls.remove(0), "Sheet1", "A2", &["y"]);
    assert_eq!(inputs(&mut app, ["A1", "A2"]), ["x", "y"]);
    assert_eq!(marked(&mut app), ["A1", "A2"]);
    app.dispatch(RejectAllAgentChanges);
    assert_eq!(inputs(&mut app, ["A1", "A2"]), array);
    let shown = ["A1", "A2"].map(|a1| app.with_workbook(|book, _| book.cell(SHEET, at(a1)).text));
    assert_eq!(shown, ["2", "4"]);
    assert!(marked(&mut app).is_empty());
    app.undo();
    assert_eq!(inputs(&mut app, ["A1", "A2"]), ["x", "y"]);
}

#[gpui_kit::test]
fn a_review_shortcut_with_nothing_to_review_says_nothing_while_typing(cx: &mut TestAppContext) {
    let (mut app, _) = opened(cx, one_two_three(), 0);
    app.select("C1");
    focus_grid(&mut app);
    app.press("f2");
    app.type_text("draft");
    app.dispatch(RejectAllAgentChanges);
    assert!(app.notice_texts().is_empty());
}

#[gpui_kit::test]
fn cells_under_a_paste_special_leave_the_review_and_the_rest_is_rejected(cx: &mut TestAppContext) {
    let mut book = one_two_three();
    book.set_input(SHEET, at("C1"), "8").unwrap();
    let (mut app, mut calls) = opened(cx, book, 1);
    let zeros = ["0", "0", "0"];
    agent_writes(&mut app, calls.remove(0), "Sheet1", "A1", &zeros);
    app.select("C1");
    app.dispatch(Copy);
    app.select("A1");
    app.dispatch(PasteSpecial);
    app.dispatch(ApplyPasteSpecial);
    assert_eq!(app.input("A1"), "8");
    assert_eq!(pending(&mut app), 2);
    app.click_center("review-reject-all");
    assert_eq!(inputs(&mut app, ["A1", "A2", "A3"]), ["8", "2", "3"]);
}

#[gpui_kit::test]
fn cells_cut_with_paste_special_leave_the_review_with_a_notice(cx: &mut TestAppContext) {
    let mut app = zeros_over_one_two_three(cx);
    app.select("A2");
    app.dispatch(Cut);
    app.select("D5");
    app.dispatch(PasteSpecial);
    app.dispatch(ApplyPasteSpecial);
    assert_eq!(pending(&mut app), 2);
    assert!(says_kept(&mut app, 1));
    app.click_center("review-reject-all");
    assert_eq!(
        inputs(&mut app, ["A1", "A2", "A3", "D5"]),
        ["1", "", "3", "0"]
    );
}

#[gpui_kit::test]
fn two_writes_moved_by_an_insert_are_rejected_one_after_the_other(cx: &mut TestAppContext) {
    let (mut app, mut calls) = opened(cx, one_two_three(), 2);
    agent_writes(&mut app, calls.remove(0), "Sheet1", "A1", &["0", "0"]);
    app.select("A1:XFD1");
    app.dispatch(InsertRows);
    agent_writes(&mut app, calls.remove(0), "Sheet1", "A3", &["5", "5"]);
    app.select("A1:XFD1");
    app.dispatch(InsertRows);
    assert_eq!(pending(&mut app), 1);
    reject_all(&mut app);
    assert_eq!(pending(&mut app), 2);
    reject_all(&mut app);
    assert_eq!(
        inputs(&mut app, ["A2", "A3", "A4", "A5"]),
        ["", "1", "0", "3"]
    );
}

#[gpui_kit::test]
fn a_write_after_an_insert_in_the_same_batch_keeps_the_older_change(cx: &mut TestAppContext) {
    let (mut app, _) = an_insert_waiting_above_a_write(cx, 2);
    app.update_in(|workspace, window, cx| {
        workspace.decide_agent_change(Decision::Allow, window, cx)
    });
    app.settle();
    assert_eq!(marked(&mut app), ["A5", "A6"]);
    reject_all(&mut app);
    reject_all(&mut app);
    assert_eq!(inputs(&mut app, ["A5", "A6"]), ["", "a"]);
    assert_eq!(pending(&mut app), 0);
}

#[gpui_kit::test]
fn a_paste_after_an_insert_in_the_same_batch_keeps_the_change(cx: &mut TestAppContext) {
    let (mut app, _) = an_insert_waiting_above_a_write(cx, 1);
    app.update(|_, cx| cx.write_to_clipboard(ClipboardItem::new_string("x".to_string())));
    select_unsettled(&mut app, "A5", "A5");
    app.dispatch_unsettled(Paste);
    app.settle();
    assert_eq!(marked(&mut app), ["A6"]);
    reject_all(&mut app);
    assert_eq!(inputs(&mut app, ["A5", "A6"]), ["x", "a"]);
}

#[gpui_kit::test]
fn a_reject_that_waits_is_not_shown_as_kept(cx: &mut TestAppContext) {
    let mut app = zeros_over_one_two_three(cx);
    edit_running(&mut app);
    app.update_in_window(|workspace, window, cx| {
        workspace.reject_all_review(window, cx);
        workspace.keep_all_review(window, cx);
        workspace.keep_review_cell(window, cx);
        let review = &workspace.documents.active().unwrap().review;
        assert_eq!(review.current().unwrap().cells().len(), 3);
    });
    assert_eq!(
        app.notice_severity(STILL_CALCULATING),
        Some(Severity::Warning)
    );
    assert_eq!(inputs(&mut app, ["A1", "A2", "A3"]), ["1", "2", "3"]);
    assert_eq!(pending(&mut app), 0);
}

fn assert_a_cell_is_not_decided_while_its_mark_is_where_it_was(
    cx: &mut TestAppContext,
    decide: fn(&mut Workspace, &mut Window, &mut Context<Workspace>),
) {
    let (mut app, _) = an_insert_waiting_above_a_write(cx, 1);
    select_unsettled(&mut app, "A5", "A5");
    app.update_in_window(decide);
    assert_eq!(
        app.notice_severity(STILL_CALCULATING),
        Some(Severity::Warning)
    );
    assert_eq!(marked(&mut app), ["A6"]);
    assert_eq!(app.input("A6"), "x");
}

#[gpui_kit::test]
fn a_cell_is_not_kept_while_its_mark_is_where_it_was(cx: &mut TestAppContext) {
    assert_a_cell_is_not_decided_while_its_mark_is_where_it_was(cx, Workspace::keep_review_cell);
}

#[gpui_kit::test]
fn a_cell_is_not_rejected_while_its_mark_is_where_it_was(cx: &mut TestAppContext) {
    assert_a_cell_is_not_decided_while_its_mark_is_where_it_was(cx, Workspace::reject_review_cell);
}

#[gpui_kit::test]
fn a_cell_the_user_enters_as_the_agent_left_it_leaves_the_review(cx: &mut TestAppContext) {
    let mut app = zeros_over_one_two_three(cx);
    app.update_in_window(|workspace, window, cx| {
        assert!(workspace.commit_text(SHEET, at("A1"), "0".to_string(), window, cx));
    });
    assert_eq!(marked(&mut app), ["A2", "A3"]);
    app.select("A2");
    app.commit_to_selection("0");
    assert_eq!(marked(&mut app), ["A3"]);
}

// More rows than the 256 cells that the engine keeps as one area.
const FILLED_ROWS: usize = 300;

// Column A counts from 1, and an agent wrote over C2:C4 what filling `=$A1*2` down would leave.
fn doubled_by_an_agent(cx: &mut TestAppContext) -> Harness<'_> {
    doubled_in(cx, counted(FILLED_ROWS))
}

fn counted(rows: usize) -> Workbook {
    let mut book = Workbook::new_empty().unwrap();
    let numbers: Vec<Vec<String>> = (1..=rows).map(|n| vec![n.to_string()]).collect();
    book.set_inputs(SHEET, at("A1"), &numbers).unwrap();
    book
}

// `counted`, with a filter on column B that hides the rows `hidden` picks.
pub(super) fn filtered(rows: usize, hidden: impl Fn(usize) -> bool) -> Workbook {
    let mut book = counted(rows);
    let picks: Vec<Vec<String>> = (1..=rows)
        .map(|row| vec![if hidden(row) { "no" } else { "yes" }.to_string()])
        .collect();
    book.set_inputs(SHEET, at("B1"), &picks).unwrap();
    let list = Range::parse_a1(&format!("A1:B{rows}")).unwrap();
    book.toggle_auto_filter(SHEET, list).unwrap();
    let shown = ShownValues {
        values: ["yes".to_string()].into_iter().collect(),
        blanks: false,
    };
    book.set_column_filter(SHEET, at("B1").col, Some(shown))
        .unwrap();
    book
}

fn doubled_in(cx: &mut TestAppContext, mut book: Workbook) -> Harness<'_> {
    book.set_input(SHEET, at("C1"), "=$A1*2").unwrap();
    let (mut app, mut calls) = opened(cx, book, 1);
    let doubled = ["=$A2*2", "=$A3*2", "=$A4*2"];
    agent_writes(&mut app, calls.remove(0), "Sheet1", "C2", &doubled);
    assert_eq!(marked(&mut app), ["C2", "C3", "C4"]);
    app
}

fn assert_the_fill_stays(app: &mut Harness<'_>) {
    assert_eq!(pending(app), 0);
    assert!(!says_kept(app, 3));
    reject_all(app);
    assert_eq!(
        inputs(app, ["C2", "C4", "C300"]),
        ["=$A2*2", "=$A4*2", "=$A300*2"]
    );
}

#[gpui_kit::test]
fn dragging_the_fill_handle_over_a_change_settles_it(cx: &mut TestAppContext) {
    let mut app = doubled_by_an_agent(cx);
    app.drag_fill_handle("C1:C1", "C1:C300");
    assert_the_fill_stays(&mut app);
}

#[gpui_kit::test]
fn a_fill_between_many_hidden_rows_settles_the_changes_it_writes_over(cx: &mut TestAppContext) {
    let mut app = doubled_in(cx, filtered(600, |row| row > 4 && row % 2 == 1));
    app.drag_fill_handle("C1:C1", "C1:C600");
    assert_eq!(pending(&mut app), 0);
    reject_all(&mut app);
    assert_eq!(
        inputs(&mut app, ["C2", "C4", "C5", "C600"]),
        ["=$A2*2", "=$A4*2", "", "=$A600*2"]
    );
}

#[gpui_kit::test]
fn a_change_in_a_row_that_a_fill_skips_stays_in_the_review(cx: &mut TestAppContext) {
    let mut app = doubled_in(cx, filtered(FILLED_ROWS, |row| row == 3));
    app.drag_fill_handle("C1:C1", "C1:C300");
    assert_eq!(marked(&mut app), ["C3"]);
    reject_all(&mut app);
    assert_eq!(
        inputs(&mut app, ["C2", "C3", "C4"]),
        ["=$A2*2", "", "=$A4*2"]
    );
}

#[gpui_kit::test]
fn a_series_over_a_change_settles_it(cx: &mut TestAppContext) {
    let mut book = Workbook::new_empty().unwrap();
    book.set_input(SHEET, at("C1"), "1").unwrap();
    let (mut app, mut calls) = opened(cx, book, 1);
    agent_writes(&mut app, calls.remove(0), "Sheet1", "C2", &["2", "3", "4"]);
    assert_eq!(marked(&mut app), ["C2", "C3", "C4"]);
    app.select("C1:C300");
    app.dispatch(FillSeries);
    app.dispatch(ApplyFillSeries);
    app.dispatch(ConfirmFillSeries);
    assert_eq!(pending(&mut app), 0);
    reject_all(&mut app);
    assert_eq!(inputs(&mut app, ["C2", "C4", "C300"]), ["2", "4", "300"]);
}

#[gpui_kit::test]
fn filling_down_over_a_change_settles_it(cx: &mut TestAppContext) {
    let mut app = doubled_by_an_agent(cx);
    app.select("C1:C300");
    app.dispatch(FillDown);
    assert_the_fill_stays(&mut app);
}

#[gpui_kit::test]
fn entering_a_formula_in_every_selected_cell_settles_their_changes(cx: &mut TestAppContext) {
    let mut app = doubled_by_an_agent(cx);
    app.select("C1:C300");
    app.commit_to_selection("=$A1*2");
    assert_the_fill_stays(&mut app);
}

#[gpui_kit::test]
fn a_change_above_a_fill_stays_in_the_review(cx: &mut TestAppContext) {
    let mut app = doubled_by_an_agent(cx);
    app.drag_fill_handle("C3:C3", "C3:C300");
    assert_eq!(marked(&mut app), ["C2", "C3"]);
    reject_all(&mut app);
    assert_eq!(inputs(&mut app, ["C2", "C3", "C4"]), ["", "", "=$A4*2"]);
}

#[gpui_kit::test]
fn an_agent_column_over_a_filled_one_is_recorded_cell_by_cell(cx: &mut TestAppContext) {
    let (mut app, mut calls) = opened(cx, one_two_three(), 1);
    app.select("C1:C300");
    app.commit_to_selection("=$A1*2");
    // The same as the fill left in every tenth row.
    let written: Vec<String> = (1..=FILLED_ROWS)
        .map(|row| format!("=$A{row}*{}", if row % 10 == 0 { 2 } else { 3 }))
        .collect();
    let written: Vec<&str> = written.iter().map(String::as_str).collect();
    agent_writes(&mut app, calls.remove(0), "Sheet1", "C1", &written);
    assert_eq!(pending(&mut app), FILLED_ROWS - FILLED_ROWS / 10);
    app.select("A1:XFD1");
    app.dispatch(InsertRows);
    assert_eq!(pending(&mut app), FILLED_ROWS - FILLED_ROWS / 10);
    reject_all(&mut app);
    assert_eq!(pending(&mut app), 0);
    assert_eq!(
        inputs(&mut app, ["C1", "C2", "C11", "C301"]),
        ["", "=$A2*2", "=$A11*2", "=$A301*2"]
    );
}

#[gpui_kit::test]
fn a_reject_during_a_goal_seek_preview_keeps_the_review(cx: &mut TestAppContext) {
    let mut book = one_two_three();
    book.set_input(SHEET, at("D1"), "2").unwrap();
    book.set_input(SHEET, at("E1"), "=D1*3").unwrap();
    let (mut app, mut calls) = opened(cx, book, 1);
    agent_writes(&mut app, calls.remove(0), "Sheet1", "A1", &["0"]);
    app.select("E1");
    app.dispatch(GoalSeek);
    app.update_in(|workspace, window, cx| {
        let Session::Entry(entry) = &workspace.goal_seek else {
            panic!("the Goal Seek dialog is open");
        };
        entry
            .to
            .update(cx, |state, cx| state.set_value("12", window, cx));
        entry
            .by
            .update(cx, |state, cx| state.set_value("D1", window, cx));
    });
    app.dispatch(ApplyGoalSeek);
    reject_all(&mut app);
    assert_eq!(pending(&mut app), 1);
    let refused = "Finish Goal Seek first: OK keeps the solution, Cancel restores the old values.";
    assert_eq!(app.notice_severity(refused), Some(Severity::Warning));
    app.dispatch(CloseGoalSeek);
    reject_all(&mut app);
    assert_eq!(app.input("A1"), "1");
    assert_eq!(pending(&mut app), 0);
}

#[gpui_kit::test]
fn a_reject_while_a_command_blocks_editing_keeps_the_review(cx: &mut TestAppContext) {
    let mut app = zeros_over_one_two_three(cx);
    app.update(|workspace, _| {
        let document = workspace.documents.active_mut().unwrap();
        workspace.conversion = Some(Conversion {
            document: document.id,
            sheet: document.sheet,
            slot: ConversionSlot::new(),
            mark: document.edit_mark(),
            cancel: Arc::new(AtomicBool::new(false)),
            request: 0,
            phase: ConversionPhase::Scanning,
            kind: ScanKind::Convert,
        });
    });
    app.select("A2");
    app.update_in_window(|workspace, window, cx| workspace.reject_review_cell(window, cx));
    reject_all(&mut app);
    assert_eq!(pending(&mut app), 3);
    assert_eq!(
        app.notice_severity(STILL_CALCULATING),
        Some(Severity::Warning)
    );
    app.update(|workspace, _| workspace.conversion = None);
    reject_all(&mut app);
    assert_eq!(inputs(&mut app, ["A1", "A2", "A3"]), ["1", "2", "3"]);
}

#[gpui_kit::test]
fn a_reject_in_a_read_only_workbook_keeps_the_review(cx: &mut TestAppContext) {
    let mut app = zeros_over_one_two_three(cx);
    app.update(|workspace, _| workspace.documents.active_mut().unwrap().read_only = true);
    reject_all(&mut app);
    assert_eq!(pending(&mut app), 3);
    assert_eq!(app.input("A1"), "0");
    let refused = t!("notice.read_only_refused").to_string();
    assert_eq!(app.notice_severity(&refused), Some(Severity::Warning));
}

#[gpui_kit::test]
fn a_reject_pressed_twice_is_one_undo_step(cx: &mut TestAppContext) {
    let mut app = zeros_over_one_two_three(cx);
    let depth = undo_depth(&mut app);
    app.update_in_window(|workspace, window, cx| {
        workspace.reject_all_review(window, cx);
        workspace.reject_all_review(window, cx);
    });
    assert_eq!(inputs(&mut app, ["A1", "A2", "A3"]), ["1", "2", "3"]);
    assert_eq!(undo_depth(&mut app), depth + 1);
}

#[gpui_kit::test]
fn a_review_past_its_limit_says_that_the_oldest_changes_are_kept(cx: &mut TestAppContext) {
    let (mut app, mut calls) = opened(cx, one_two_three(), 2);
    app.update(|workspace, _| {
        workspace.documents.active_mut().unwrap().review = Review::with_budget(4)
    });
    agent_writes(&mut app, calls.remove(0), "Sheet1", "A1", &["50"]);
    assert!(!says_kept(&mut app, 1));
    agent_writes(&mut app, calls.remove(0), "Sheet1", "A2", &["55"]);
    assert!(says_kept(&mut app, 1));
    reject_all(&mut app);
    assert_eq!(inputs(&mut app, ["A1", "A2"]), ["50", "2"]);
}

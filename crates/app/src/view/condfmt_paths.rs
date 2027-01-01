use gpui_kit::TestAppContext;
use rust_xlsxwriter::{ConditionalFormatFormula, Format};
use zenkai_engine::{ClearedRules, Workbook};
use zenkai_i18n::t;
use zenkai_types::{CellStyle, Range};

use super::condfmt::CondFmt;
use super::harness::Harness;
use crate::actions;
use crate::document::SharedWorkbook;

const RULE_CELLS: &str = "A1:A3";

// A1:A3 hold numbers under a formula rule, which Zenkai cannot make again, so Clear Rules
// asks before it writes.
fn numbers_under_a_formula_rule() -> Workbook {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("rules.xlsx");
    let mut source = rust_xlsxwriter::Workbook::new();
    let sheet = source.add_worksheet();
    for (row, value) in [1.0, 20.0, 3.0].into_iter().enumerate() {
        sheet.write_number(row as u32, 0, value).unwrap();
    }
    let purple = Format::new().set_background_color("#7030A0");
    let formula = ConditionalFormatFormula::new()
        .set_rule("=$A1>2")
        .set_format(&purple);
    sheet.add_conditional_format(0, 0, 2, 0, &formula).unwrap();
    source.save(&path).unwrap();
    zenkai_engine::open_xlsx(&path).unwrap().workbook
}

#[derive(Debug, PartialEq)]
struct RulesState {
    rules: ClearedRules,
    shown: Vec<CellStyle>,
    undo_depth: usize,
}

fn rules_state(app: &mut Harness<'_>) -> RulesState {
    let cells = Range::parse_a1(RULE_CELLS).unwrap();
    app.with_workbook(|workbook, sheet| RulesState {
        rules: workbook
            .clear_rules_outlook(sheet, &[cells], || false)
            .unwrap(),
        shown: cells
            .positions()
            .map(|at| workbook.shown_style(sheet, at).unwrap())
            .collect(),
        undo_depth: workbook.undo_depth(),
    })
}

// An edit taken back, so a redo is waiting when the rule command starts.
fn leave_a_redo(app: &mut Harness<'_>) {
    app.select("C1");
    app.commit_to_selection("5");
    app.undo();
    assert_eq!(app.input("C1"), "");
    app.select(RULE_CELLS);
}

fn assert_redo_survived(app: &mut Harness<'_>) {
    app.dispatch(actions::Redo);
    assert_eq!(
        app.input("C1"),
        "5",
        "the redo waiting before the command is kept"
    );
}

fn idle(app: &mut Harness<'_>) -> bool {
    app.update(|workspace, _| matches!(workspace.condfmt, CondFmt::Idle))
}

#[gpui_kit::test]
fn esc_while_clear_rules_reads_the_rules_changes_nothing(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, numbers_under_a_formula_rule());
    leave_a_redo(&mut app);
    let before = rules_state(&mut app);
    assert_eq!(before.rules.removed, 1);

    app.dispatch_unsettled(actions::ClearCondRules);
    assert!(app.update(|workspace, _| matches!(workspace.condfmt, CondFmt::Reading(_))));
    app.dispatch_unsettled(zenkai_grid::Cancel);
    app.settle();

    assert!(idle(&mut app), "no alert follows a stopped read");
    assert_eq!(rules_state(&mut app), before);
    assert_redo_survived(&mut app);
}

#[gpui_kit::test]
fn esc_while_clear_rules_writes_changes_nothing(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, numbers_under_a_formula_rule());
    leave_a_redo(&mut app);
    let before = rules_state(&mut app);

    app.dispatch(actions::ClearCondRules);
    assert!(app.update(|workspace, _| matches!(workspace.condfmt, CondFmt::Alert(_))));
    app.dispatch_unsettled(actions::ConfirmClearCondRules);
    assert!(app.update(|workspace, _| matches!(workspace.condfmt, CondFmt::Working(_))));
    app.dispatch_unsettled(zenkai_grid::Cancel);
    app.settle();

    assert!(idle(&mut app));
    assert_eq!(rules_state(&mut app), before);
    assert_redo_survived(&mut app);
}

#[gpui_kit::test]
fn clear_rules_confirmed_without_esc_removes_the_rule(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, numbers_under_a_formula_rule());
    app.select(RULE_CELLS);
    let before = rules_state(&mut app);
    app.dispatch(actions::ClearCondRules);
    app.dispatch(actions::ConfirmClearCondRules);
    let after = rules_state(&mut app);
    assert_eq!(after.rules, ClearedRules::default());
    assert_eq!(after.undo_depth, before.undo_depth + 1);
}

#[gpui_kit::test]
fn esc_while_a_rule_is_added_changes_nothing(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, numbers_under_a_formula_rule());
    leave_a_redo(&mut app);
    let before = rules_state(&mut app);

    app.dispatch(actions::CondGreaterThan);
    assert!(app.update(|workspace, _| matches!(workspace.condfmt, CondFmt::Dialog(_))));
    app.dispatch_unsettled(actions::ApplyCondFmt);
    assert!(app.update(|workspace, _| matches!(workspace.condfmt, CondFmt::Working(_))));
    app.dispatch_unsettled(zenkai_grid::Cancel);
    app.settle();

    assert!(idle(&mut app));
    assert_eq!(rules_state(&mut app), before);
    assert_redo_survived(&mut app);
}

#[gpui_kit::test]
fn a_rule_applied_without_esc_is_added(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, numbers_under_a_formula_rule());
    app.select(RULE_CELLS);
    let before = rules_state(&mut app);
    app.dispatch(actions::CondGreaterThan);
    app.dispatch(actions::ApplyCondFmt);
    let after = rules_state(&mut app);
    assert_eq!(after.rules.removed, before.rules.removed + 1);
    assert_eq!(after.undo_depth, before.undo_depth + 1);
}

const COLUMN_A: &str = "A1:A1048576";

// The totals of column A asked for again with the dialog open, and one of their threads reading.
fn reading_totals(app: &mut Harness<'_>) -> SharedWorkbook {
    app.update(|workspace, cx| {
        workspace.refresh_stats(cx);
        workspace.documents.active().unwrap().shared_workbook()
    })
}

fn count(app: &mut Harness<'_>) -> Option<u64> {
    app.update(|workspace, _| workspace.stats.map(|stats| stats.count))
}

#[gpui_kit::test]
fn a_rule_applied_while_the_totals_are_made_is_added(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, numbers_under_a_formula_rule());
    app.select(COLUMN_A);
    let before = rules_state(&mut app);
    app.dispatch(actions::CondGreaterThan);
    let workbook = reading_totals(&mut app);
    let reading = workbook.read().unwrap();
    app.dispatch_unsettled(actions::ApplyCondFmt);
    drop(reading);
    app.settle();
    let refused = t!("notice.still_calculating").to_string();
    assert!(!app.notice_texts().contains(&refused));
    assert_eq!(rules_state(&mut app).undo_depth, before.undo_depth + 1);
    assert_eq!(count(&mut app), Some(3), "the totals are made after it");
}

#[gpui_kit::test]
fn a_rule_changed_while_the_totals_are_made_is_previewed(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, numbers_under_a_formula_rule());
    app.select(COLUMN_A);
    app.dispatch(actions::CondGreaterThan);
    let workbook = reading_totals(&mut app);
    let reading = workbook.read().unwrap();
    app.update(|workspace, cx| {
        if let CondFmt::Dialog(dialog) = &mut workspace.condfmt {
            dialog.preview_key = None;
        }
        workspace.request_condfmt_preview(cx);
    });
    drop(reading);
    app.settle();
    let previewed = app.update(|workspace, _| {
        matches!(&workspace.condfmt, CondFmt::Dialog(dialog) if dialog.preview_key.is_some())
    });
    assert!(previewed);
    assert_eq!(count(&mut app), Some(3), "the totals are made after it");
}

#[gpui_kit::test]
fn a_rule_check_that_waited_reads_nothing_of_an_edit_queued_meanwhile(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, numbers_under_a_formula_rule());
    app.select(COLUMN_A);
    let before = rules_state(&mut app);
    app.dispatch(actions::CondGreaterThan);
    reading_totals(&mut app);
    app.dispatch_unsettled(actions::ApplyCondFmt);
    // Queued and not begun, as while its batch waits for the workbook.
    app.update(|workspace, _| {
        let document = workspace.documents.active_mut().unwrap();
        document.queue_in_test(Box::new(|_| Ok(())));
    });
    let asked = app.update(|workspace, _| workspace.stats_request);
    app.settle();
    assert_eq!(app.update(|workspace, _| workspace.stats_request), asked);
    assert!(idle(&mut app), "the rule was for the cells before the edit");
    assert_eq!(rules_state(&mut app), before);
}

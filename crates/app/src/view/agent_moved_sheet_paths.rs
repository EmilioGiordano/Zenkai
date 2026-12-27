use gpui_kit::TestAppContext;
use zenkai_agent::settings::PermissionMode;
use zenkai_engine::Engine;
use zenkai_types::{CellPos, SheetId};

use super::agent_copy_mode_paths::{active_id, agent_writes, opened};
use super::harness::Harness;
use crate::actions;

const FIRST: SheetId = SheetId(0);
const SECOND: SheetId = SheetId(1);

fn with_another_sheet(cx: &mut TestAppContext) -> Harness<'_> {
    let mut app = opened(cx, PermissionMode::AskBeforeWrite);
    app.update_in(|workspace, window, cx| {
        workspace.edit(window, cx, |book| book.add_sheet().map(drop));
    });
    app.settle();
    app
}

fn entered(app: &mut Harness<'_>) -> [String; 2] {
    let cell = CellPos::parse_a1("C5").unwrap();
    app.with_workbook(|book, _| [FIRST, SECOND].map(|sheet| book.input(sheet, cell)))
}

#[gpui_kit::test]
fn an_agent_write_approved_after_its_sheet_moved_is_in_its_sheet(cx: &mut TestAppContext) {
    let mut app = with_another_sheet(cx);
    let id = active_id(&mut app);
    let answer = agent_writes(&mut app, id, "C5", "9");
    app.dispatch(actions::MoveSheetRight);
    app.dispatch(actions::AllowAgentChange);
    assert!(matches!(answer.try_recv(), Ok(Ok(_))));
    assert_eq!(entered(&mut app), ["", "9"]);
}

#[gpui_kit::test]
fn an_agent_write_approved_while_its_sheet_moves_is_in_its_sheet(cx: &mut TestAppContext) {
    let mut app = with_another_sheet(cx);
    let id = active_id(&mut app);
    let answer = agent_writes(&mut app, id, "C5", "9");
    app.dispatch_unsettled(actions::MoveSheetRight);
    app.dispatch(actions::AllowAgentChange);
    assert!(matches!(answer.try_recv(), Ok(Ok(_))));
    assert_eq!(entered(&mut app), ["", "9"]);
}

#[gpui_kit::test]
fn an_agent_write_approved_after_its_sheet_was_deleted_is_in_no_other(cx: &mut TestAppContext) {
    let mut app = with_another_sheet(cx);
    let id = active_id(&mut app);
    let answer = agent_writes(&mut app, id, "C5", "9");
    app.update_in(|workspace, window, cx| {
        workspace.edit(window, cx, |book| book.delete_sheet(FIRST));
    });
    app.settle();
    app.dispatch(actions::AllowAgentChange);
    assert!(matches!(answer.try_recv(), Ok(Err(_))));
    let cell = CellPos::parse_a1("C5").unwrap();
    assert_eq!(app.with_workbook(|book, _| book.input(FIRST, cell)), "");
}

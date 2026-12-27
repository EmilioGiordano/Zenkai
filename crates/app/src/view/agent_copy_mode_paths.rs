use async_channel::Receiver;
use gpui_kit::{BorrowAppContext, TestAppContext};
use zenkai_agent::settings::PermissionMode;
use zenkai_agent::tools::{
    ToolError, ToolReply, ToolRequest, ToolResult, WorkbookId, WriteCells, WriteRequest,
};
use zenkai_engine::{Engine, Workbook};
use zenkai_types::{CellPos, SheetId};

use super::harness::Harness;
use crate::actions;
use crate::agent_settings::AgentConfig;

// A1 is `=B1*2` and shows 6.
fn doubled() -> Workbook {
    let mut book = Workbook::new_empty().unwrap();
    let rows = vec![vec!["=B1*2".to_string(), "3".to_string()]];
    book.set_inputs(SheetId(0), CellPos::default(), &rows)
        .unwrap();
    book
}

pub(super) fn opened(cx: &mut TestAppContext, permission: PermissionMode) -> Harness<'_> {
    // The engine runs its edits on a thread of its own and wakes the waiting task from there.
    cx.executor().allow_parking();
    let mut app = Harness::open(cx, doubled());
    app.update_app(|cx| {
        cx.update_global::<AgentConfig, _>(|config, _| {
            config.state.current.agents.permission = permission;
        });
    });
    app
}

pub(super) fn active_id(app: &mut Harness<'_>) -> WorkbookId {
    app.update(|workspace, _| workspace.documents.active_id())
        .expect("a workbook is open")
}

pub(super) fn agent_writes(
    app: &mut Harness<'_>,
    workbook: WorkbookId,
    start: &str,
    entry: &str,
) -> Receiver<ToolResult> {
    let request = ToolRequest::Write(
        workbook,
        WriteRequest::WriteCells(WriteCells {
            workbook,
            sheet: "Sheet1".to_string(),
            start: start.to_string(),
            rows: vec![vec![entry.to_string()]],
        }),
    );
    let (reply, answer) = async_channel::bounded(1);
    app.update(|workspace, cx| {
        let endpoint = workspace.agent.endpoint();
        cx.background_executor()
            .spawn(async move {
                let result = endpoint.call(request).await;
                reply.send(result).await.expect("the test waits for it");
            })
            .detach();
    });
    app.settle();
    answer
}

fn assert_written(answer: &Receiver<ToolResult>) {
    let answer = answer.try_recv().expect("the agent got an answer");
    assert!(matches!(answer, Ok(ToolReply::Written(_))), "{answer:?}");
}

fn in_copy_mode(app: &mut Harness<'_>) -> bool {
    app.update(|workspace, cx| {
        let framed = !workspace.grid.read(cx).marquee().is_empty();
        assert_eq!(framed, workspace.clipboard_source.is_some());
        framed
    })
}

fn paste_at(app: &mut Harness<'_>, a1: &str) {
    app.select(a1);
    app.dispatch(actions::Paste);
}

#[gpui_kit::test]
fn a_cut_pasted_after_an_agent_write_keeps_what_the_agent_wrote(cx: &mut TestAppContext) {
    let mut app = opened(cx, PermissionMode::Automatic);
    app.select("A1");
    app.dispatch(actions::Cut);
    assert!(in_copy_mode(&mut app));
    let id = active_id(&mut app);
    let answer = agent_writes(&mut app, id, "A1", "5");
    assert_written(&answer);
    assert!(!in_copy_mode(&mut app));
    paste_at(&mut app, "D1");
    assert_eq!(["A1", "D1"].map(|a1| app.input(a1)), ["5", "6"]);
    app.undo();
    assert_eq!(["A1", "D1"].map(|a1| app.input(a1)), ["5", ""]);
    app.undo();
    assert_eq!(["A1", "D1"].map(|a1| app.input(a1)), ["=B1*2", ""]);
}

#[gpui_kit::test]
fn a_copy_pasted_after_an_agent_write_does_not_bring_the_old_formula(cx: &mut TestAppContext) {
    let mut app = opened(cx, PermissionMode::Automatic);
    app.select("A1");
    app.dispatch(actions::Copy);
    let id = active_id(&mut app);
    let answer = agent_writes(&mut app, id, "B1", "4");
    assert_written(&answer);
    assert!(!in_copy_mode(&mut app));
    paste_at(&mut app, "D1");
    assert_eq!(app.input("D1"), "6");
}

#[gpui_kit::test]
fn an_agent_write_the_user_denies_keeps_the_cut(cx: &mut TestAppContext) {
    let mut app = opened(cx, PermissionMode::AskBeforeWrite);
    app.select("A1");
    app.dispatch(actions::Cut);
    let id = active_id(&mut app);
    let answer = agent_writes(&mut app, id, "A1", "5");
    app.press("alt-n");
    assert_eq!(answer.try_recv(), Ok(Err(ToolError::Declined)));
    assert!(in_copy_mode(&mut app));
    paste_at(&mut app, "D1");
    assert_eq!(["A1", "D1"].map(|a1| app.input(a1)), ["", "=B1*2"]);
}

#[gpui_kit::test]
fn an_agent_write_in_another_workbook_keeps_the_cut(cx: &mut TestAppContext) {
    let mut app = opened(cx, PermissionMode::Automatic);
    let other = active_id(&mut app);
    app.update_in_window(|workspace, window, cx| {
        workspace.documents.create(doubled());
        workspace.reset_grid(window, cx);
    });
    assert_ne!(active_id(&mut app), other);
    app.select("A1");
    app.dispatch(actions::Cut);
    let answer = agent_writes(&mut app, other, "A1", "5");
    assert_written(&answer);
    assert!(in_copy_mode(&mut app));
    paste_at(&mut app, "D1");
    assert_eq!(["A1", "D1"].map(|a1| app.input(a1)), ["", "=B1*2"]);
}

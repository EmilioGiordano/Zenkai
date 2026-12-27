use async_channel::Receiver;
use gpui_kit::{BorrowAppContext, TestAppContext};
use zenkai_agent::settings::{Escalation, HeldChange, PermissionMode, Settings};
use zenkai_agent::settings_file::{self, SettingsPaths};
use zenkai_agent::tools::{
    self, CallOrigin, ToolError, ToolReply, ToolRequest, ToolResult, WriteCells, WriteRequest,
    plan_write,
};
use zenkai_engine::{Engine, Workbook};
use zenkai_i18n::t;
use zenkai_types::{CellPos, SheetId};

use super::agent_calls::Change;
use super::calm_panels_paths::hold_settings;
use super::dialog_button::ANSWER_GRACE;
use super::harness::Harness;
use super::notices::NoticeKind;
use crate::agent_settings::AgentConfig;
use crate::updates::Version;

const SHEET: SheetId = SheetId(0);

fn asking_to_write<'a>(
    cx: &'a mut TestAppContext,
    entry: &str,
) -> (Harness<'a>, Receiver<ToolResult>) {
    asking_from(CallOrigin::External, cx, entry)
}

fn asking_from<'a>(
    origin: CallOrigin,
    cx: &'a mut TestAppContext,
    entry: &str,
) -> (Harness<'a>, Receiver<ToolResult>) {
    // The engine runs its edits on a thread of its own and wakes the waiting task from there.
    cx.executor().allow_parking();
    let (endpoint, calls) = tools::channel();
    let (reply, answer) = async_channel::bounded(1);
    cx.executor()
        .spawn(async move {
            let result = endpoint
                .call_from(ToolRequest::ListWorkbooks, None, origin)
                .await;
            reply.send(result).await.expect("the test waits for it");
        })
        .detach();
    cx.run_until_parked();
    let call = calls.try_recv().expect("the call reached the app");
    let mut book = Workbook::new_empty().unwrap();
    let rows = vec![vec!["1".to_string()]];
    book.set_inputs(SHEET, CellPos::default(), &rows).unwrap();
    let mut app = Harness::open(cx, book);
    let entry = entry.to_string();
    if origin == CallOrigin::Chat {
        // Not `open_chat`, which would start the agent program of this machine.
        app.update_in(|workspace, window, cx| {
            workspace.chat_panel(window, cx);
            workspace.chat.open = true;
        });
    }
    app.update_in(|workspace, window, cx| {
        let document = workspace.documents.active().expect("a workbook is open");
        let (id, generation) = (document.id, document.generation());
        let request = WriteRequest::WriteCells(WriteCells {
            workbook: id,
            sheet: "Sheet1".to_string(),
            start: "A1".to_string(),
            rows: vec![vec![entry]],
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
    (app, answer)
}

fn answer_of(answer: &Receiver<ToolResult>) -> ToolResult {
    answer.try_recv().expect("the agent got an answer")
}

fn allowed_and_written(app: &mut Harness<'_>, answer: &Receiver<ToolResult>) {
    assert_eq!(app.input("A1"), "5");
    assert!(matches!(answer_of(answer), Ok(ToolReply::Written(_))));
    assert!(app.drawn_bounds("agent-allow").is_none());
    app.undo();
    assert_eq!(app.input("A1"), "1");
}

fn denied_and_untouched(app: &mut Harness<'_>, answer: &Receiver<ToolResult>) {
    assert_eq!(app.input("A1"), "1");
    assert_eq!(answer_of(answer), Err(ToolError::Declined));
    assert!(app.drawn_bounds("agent-allow").is_none());
    app.undo();
    assert_eq!(
        app.input("A1"),
        "",
        "the only step left to undo is the one that wrote the fixture"
    );
}

#[gpui_kit::test]
fn allow_on_the_strip_writes_the_agent_change_in_one_undo_step(cx: &mut TestAppContext) {
    let (mut app, answer) = asking_to_write(cx, "5");
    app.click_center("agent-allow");
    allowed_and_written(&mut app, &answer);
}

#[gpui_kit::test]
fn alt_y_allows_the_agent_change(cx: &mut TestAppContext) {
    let (mut app, answer) = asking_to_write(cx, "5");
    app.press("alt-y");
    allowed_and_written(&mut app, &answer);
}

#[gpui_kit::test]
fn deny_on_the_strip_writes_nothing(cx: &mut TestAppContext) {
    let (mut app, answer) = asking_to_write(cx, "5");
    app.click_center("agent-deny");
    denied_and_untouched(&mut app, &answer);
}

#[gpui_kit::test]
fn alt_n_denies_the_agent_change(cx: &mut TestAppContext) {
    let (mut app, answer) = asking_to_write(cx, "5");
    app.press("alt-n");
    denied_and_untouched(&mut app, &answer);
}

#[gpui_kit::test]
fn enter_on_the_focused_strip_denies_the_agent_change(cx: &mut TestAppContext) {
    let (mut app, answer) = asking_to_write(cx, "5");
    app.press("enter");
    denied_and_untouched(&mut app, &answer);
}

fn press_tab(app: &mut Harness<'_>, times: usize) {
    for _ in 0..times {
        app.press("tab");
    }
}

#[gpui_kit::test]
fn enter_on_the_focused_allow_button_allows_instead_of_denying(cx: &mut TestAppContext) {
    let (mut app, answer) = asking_to_write(cx, "5");
    press_tab(&mut app, 2);
    app.advance(ANSWER_GRACE);
    app.press("enter");
    allowed_and_written(&mut app, &answer);
}

#[gpui_kit::test]
fn keys_already_on_their_way_when_the_strip_appears_do_not_allow(cx: &mut TestAppContext) {
    let (mut app, answer) = asking_to_write(cx, "5");
    press_tab(&mut app, 2);
    app.press("enter");
    app.press("space");
    assert_eq!(app.input("A1"), "1");
    assert!(answer.try_recv().is_err(), "the strip still asks");
    assert!(app.drawn_bounds("agent-allow").is_some());
    app.advance(ANSWER_GRACE);
    app.press("enter");
    allowed_and_written(&mut app, &answer);
}

#[gpui_kit::test]
fn a_key_held_down_since_before_does_not_allow(cx: &mut TestAppContext) {
    let (mut app, answer) = asking_to_write(cx, "5");
    press_tab(&mut app, 2);
    app.advance(ANSWER_GRACE);
    app.repeat_held_key("enter");
    assert_eq!(app.input("A1"), "1");
    assert!(answer.try_recv().is_err(), "the strip still asks");
    app.press("enter");
    allowed_and_written(&mut app, &answer);
}

#[gpui_kit::test]
fn keys_already_on_their_way_do_not_allow_on_the_card_of_the_chat(cx: &mut TestAppContext) {
    let (mut app, answer) = asking_from(CallOrigin::Chat, cx, "5");
    assert!(
        app.drawn_bounds("agent-allow").is_none(),
        "the chat carries the question, not the strip"
    );
    // Past the button that shows the cells.
    press_tab(&mut app, 2);
    app.press("space");
    assert_eq!(app.input("A1"), "1");
    assert!(answer.try_recv().is_err(), "the card still asks");
    app.advance(ANSWER_GRACE);
    app.press("space");
    allowed_and_written(&mut app, &answer);
}

#[gpui_kit::test]
fn a_key_on_deny_answers_as_soon_as_the_strip_appears(cx: &mut TestAppContext) {
    let (mut app, answer) = asking_to_write(cx, "5");
    press_tab(&mut app, 1);
    app.press("space");
    denied_and_untouched(&mut app, &answer);
}

#[gpui_kit::test]
fn enter_on_the_focused_deny_button_denies(cx: &mut TestAppContext) {
    let (mut app, answer) = asking_to_write(cx, "5");
    press_tab(&mut app, 1);
    app.press("enter");
    denied_and_untouched(&mut app, &answer);
}

fn automatic_request() -> HeldChange {
    let mut settings = Settings::default();
    settings.agents.permission = PermissionMode::Automatic;
    HeldChange {
        settings,
        escalations: vec![Escalation::WriteWithoutAsking],
    }
}

fn permission_in_force(app: &mut Harness<'_>) -> PermissionMode {
    app.update(|_, cx| cx.global::<AgentConfig>().state.current.agents.permission)
}

fn held_is_pending(app: &mut Harness<'_>) -> bool {
    app.update(|_, cx| cx.global::<AgentConfig>().state.held.is_some())
}

#[gpui_kit::test]
fn allow_on_the_held_strip_applies_the_requested_setting(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, Workbook::new_empty().unwrap());
    hold_settings(&mut app, Some(automatic_request()));
    assert_eq!(
        permission_in_force(&mut app),
        PermissionMode::AskBeforeWrite
    );
    app.click_center("held-apply");
    assert_eq!(permission_in_force(&mut app), PermissionMode::Automatic);
    assert!(!held_is_pending(&mut app));
}

#[gpui_kit::test]
fn dont_allow_on_the_held_strip_keeps_the_safe_value_and_rewrites_the_file(
    cx: &mut TestAppContext,
) {
    let folder = tempfile::tempdir().unwrap();
    let paths = SettingsPaths {
        folder: folder.path().to_path_buf(),
    };
    settings_file::update(&paths, |file| {
        file.agents.permission = PermissionMode::Automatic
    })
    .unwrap();
    let mut app = Harness::open(cx, Workbook::new_empty().unwrap());
    app.update(|_, cx| {
        cx.update_global::<AgentConfig, _>(|config, _| config.paths = Some(paths.clone()))
    });
    hold_settings(&mut app, Some(automatic_request()));
    app.click_center("held-keep");
    assert_eq!(
        permission_in_force(&mut app),
        PermissionMode::AskBeforeWrite
    );
    assert!(!held_is_pending(&mut app));
    let file = settings_file::load(&paths.settings()).unwrap();
    assert_eq!(file.agents.permission, PermissionMode::AskBeforeWrite);
}

#[gpui_kit::test]
fn enter_on_the_focused_held_allow_button_applies_instead_of_keeping(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, Workbook::new_empty().unwrap());
    hold_settings(&mut app, Some(automatic_request()));
    press_tab(&mut app, 1);
    app.advance(ANSWER_GRACE);
    app.press("enter");
    assert_eq!(permission_in_force(&mut app), PermissionMode::Automatic);
    assert!(!held_is_pending(&mut app));
}

#[gpui_kit::test]
fn a_newer_request_on_the_held_strip_starts_its_moment_again(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, Workbook::new_empty().unwrap());
    hold_settings(&mut app, Some(automatic_request()));
    press_tab(&mut app, 1);
    app.press("enter");
    assert!(held_is_pending(&mut app), "the strip has just appeared");
    app.advance(ANSWER_GRACE);
    let mut newer = automatic_request();
    newer.escalations.push(Escalation::WriteWithoutAsking);
    hold_settings(&mut app, Some(newer));
    app.press("enter");
    assert!(held_is_pending(&mut app), "the strip has just changed");
    app.advance(ANSWER_GRACE);
    app.press("enter");
    assert_eq!(permission_in_force(&mut app), PermissionMode::Automatic);
}

#[gpui_kit::test]
fn enter_on_the_held_strip_itself_keeps_the_current_settings(cx: &mut TestAppContext) {
    let folder = tempfile::tempdir().unwrap();
    let paths = SettingsPaths {
        folder: folder.path().to_path_buf(),
    };
    let mut app = Harness::open(cx, Workbook::new_empty().unwrap());
    app.update(|_, cx| {
        cx.update_global::<AgentConfig, _>(|config, _| config.paths = Some(paths.clone()))
    });
    hold_settings(&mut app, Some(automatic_request()));
    app.press("enter");
    assert_eq!(
        permission_in_force(&mut app),
        PermissionMode::AskBeforeWrite
    );
    assert!(!held_is_pending(&mut app));
}

#[gpui_kit::test]
fn dont_allow_without_a_settings_folder_changes_nothing_and_keeps_asking(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, Workbook::new_empty().unwrap());
    hold_settings(&mut app, Some(automatic_request()));
    app.click_center("held-keep");
    assert_eq!(
        permission_in_force(&mut app),
        PermissionMode::AskBeforeWrite
    );
    assert!(held_is_pending(&mut app));
    assert!(app.drawn_bounds("held-keep").is_some());
}

fn with_an_update_card(cx: &mut TestAppContext) -> Harness<'_> {
    let mut app = Harness::open(cx, Workbook::new_empty().unwrap());
    app.update(|workspace, cx| {
        workspace.notices.post_update(
            NoticeKind::UpdateAvailable(Version::parse_bare("9.9.9").unwrap()),
            "Zenkai 9.9.9".into(),
            "12:00:00".into(),
        );
        cx.notify();
    });
    app.settle();
    app
}

#[gpui_kit::test]
fn update_now_on_the_card_runs_the_update_command(cx: &mut TestAppContext) {
    let mut app = with_an_update_card(cx);
    app.click_center("update-now");
    assert!(
        app.notice_texts()
            .contains(&t!("update.none_available").to_string()),
        "no update is known to the updater, so the command says so"
    );
}

#[gpui_kit::test]
fn later_on_the_card_dismisses_it(cx: &mut TestAppContext) {
    let mut app = with_an_update_card(cx);
    assert!(app.drawn_bounds("update-later").is_some());
    app.click_center("update-later");
    assert!(app.drawn_bounds("update-later").is_none());
    assert!(app.update(|workspace, _| workspace.notices.card().is_none()));
}

#[gpui_kit::test]
fn a_press_on_a_card_button_does_not_select_the_cell_under_the_card(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, Workbook::new_empty().unwrap());
    app.update(|workspace, cx| workspace.notify(super::Severity::Error, "Could not save.", cx));
    app.settle();
    app.select("A1");
    let before = app.update(|workspace, cx| workspace.grid.read(cx).selection());
    app.mouse_down_center("notice-copy");
    let after = app.update(|workspace, cx| workspace.grid.read(cx).selection());
    assert_eq!(before, after);
}

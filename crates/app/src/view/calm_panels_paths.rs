use gpui_kit::{Action, BorrowAppContext, FocusHandle, Focusable, TestAppContext, px};
use zenkai_agent::settings::{HeldChange, Settings};
use zenkai_agent::settings_file::SettingsPaths;
use zenkai_engine::{Engine, Workbook};
use zenkai_pdf_host::wire::{OpenError, Reply};
use zenkai_types::{CellPos, CellRef, SheetId};

use super::Severity;
use super::agent_review::AgentWrite;
use super::harness::Harness;
use crate::actions::{KeepAllAgentChanges, RejectAllAgentChanges, Replace};
use crate::agent_review::{CellChange, Written};
use crate::agent_settings::AgentConfig;
use crate::focus_ring::InputMode;
use crate::updates::{Note, Notes, Updates, Version};

const SHEET: SheetId = SheetId(0);

pub(super) fn with_a_pending_review(cx: &mut TestAppContext) -> Harness<'_> {
    pending_review_over(cx, "9")
}

// A1 and B1 were `1` and `2` before an agent wrote `9` and `8`; `a1_now` is what A1 holds
// when the user resolves the review.
pub(super) fn pending_review_over<'a>(cx: &'a mut TestAppContext, a1_now: &str) -> Harness<'a> {
    let mut book = Workbook::new_empty().unwrap();
    let rows = vec![vec![a1_now.to_string(), "8".to_string()]];
    book.set_inputs(SHEET, CellPos::default(), &rows).unwrap();
    let mut app = Harness::open(cx, book);
    app.update_in(|workspace, _, cx| {
        let document = workspace.documents.active().expect("a workbook is open");
        let write = AgentWrite {
            id: document.id,
            generation: document.generation(),
            agent: "Claude".to_string(),
            description: "Set A1 and B1".to_string(),
            sheet_name: "Sheet1".to_string(),
        };
        let change = |a1: &str, old: &str, new: &str| CellChange {
            cell: CellRef {
                sheet: SHEET,
                pos: CellPos::parse_a1(a1).unwrap(),
            },
            old: old.to_string(),
            new: new.to_string(),
            before: old.into(),
            after: new.into(),
        };
        let changes = vec![change("A1", "1", "9"), change("B1", "2", "8")];
        let workbook = document.workbook().expect("no recalculation is running");
        let written = Written::now(&workbook, SHEET, changes);
        drop(workbook);
        workspace.record_agent_review(write, written, cx);
    });
    app.settle();
    focus_grid(&mut app);
    app
}

pub(super) fn grid_focus(app: &mut Harness<'_>) -> FocusHandle {
    app.update(|workspace, cx| workspace.grid.focus_handle(cx))
}

pub(super) fn focus_grid(app: &mut Harness<'_>) {
    let grid = grid_focus(app);
    app.update_in(|_, window, cx| window.focus(&grid, cx));
    app.settle();
}

pub(super) fn hold_settings(app: &mut Harness<'_>, held: Option<HeldChange>) {
    app.update_in(|workspace, window, cx| {
        cx.update_global::<AgentConfig, _>(|config, _| config.state.held = held);
        workspace.on_settings_changed(window, cx);
    });
    app.settle();
}

pub(super) fn dangerous_change() -> HeldChange {
    HeldChange {
        settings: Settings::default(),
        escalations: Vec::new(),
    }
}

fn tab_into(app: &mut Harness<'_>, strip: &FocusHandle) {
    for _ in 0..8 {
        if app.contains_focus(strip) && !app.is_focused(strip) {
            return;
        }
        app.press("tab");
    }
    panic!("Tab never reached a button inside the strip");
}

#[gpui_kit::test]
fn a_click_on_a_review_bar_button_leaves_the_focus_in_the_grid(cx: &mut TestAppContext) {
    let mut app = with_a_pending_review(cx);
    let grid = grid_focus(&mut app);
    app.click_center("review-next");
    assert!(app.is_focused(&grid));
}

#[gpui_kit::test]
fn a_press_on_a_notice_card_button_leaves_the_focus_in_the_grid(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, Workbook::new_empty().unwrap());
    app.update(|workspace, cx| workspace.notify(Severity::Error, "Could not save.", cx));
    app.settle();
    focus_grid(&mut app);
    let grid = grid_focus(&mut app);
    app.mouse_down_center("notice-copy");
    assert!(app.is_focused(&grid));
}

#[gpui_kit::test]
fn a_press_on_a_held_settings_button_leaves_the_focus_on_the_strip_that_took_it(
    cx: &mut TestAppContext,
) {
    let mut app = Harness::open(cx, Workbook::new_empty().unwrap());
    hold_settings(&mut app, Some(dangerous_change()));
    let strip = app.update(|workspace, _| workspace.held_focus.clone());
    assert!(
        app.is_focused(&strip),
        "the strip takes the keyboard by itself"
    );
    app.mouse_down_center("held-apply");
    assert!(app.is_focused(&strip));
}

#[gpui_kit::test]
fn a_strip_that_took_the_focus_is_ringed_even_after_a_mouse_input(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, Workbook::new_empty().unwrap());
    hold_settings(&mut app, Some(dangerous_change()));
    app.set_input_mode(InputMode::Pointer);
    assert!(app.rings_drawn() > 0);
}

#[gpui_kit::test]
fn the_focus_returns_to_the_grid_when_the_held_strip_closes_with_a_button_focused(
    cx: &mut TestAppContext,
) {
    let mut app = Harness::open(cx, Workbook::new_empty().unwrap());
    let grid = grid_focus(&mut app);
    app.update_in(|_, window, cx| window.focus(&grid, cx));
    hold_settings(&mut app, Some(dangerous_change()));
    let strip = app.update(|workspace, _| workspace.held_focus.clone());
    tab_into(&mut app, &strip);
    hold_settings(&mut app, None);
    assert!(app.is_focused(&grid));
}

fn with_the_held_strip_up<'a>(
    cx: &'a mut TestAppContext,
    folder: &tempfile::TempDir,
) -> Harness<'a> {
    cx.executor().allow_parking();
    let paths = SettingsPaths {
        folder: folder.path().to_path_buf(),
    };
    let mut app = Harness::open(cx, Workbook::new_empty().unwrap());
    app.update(|_, cx| {
        cx.update_global::<AgentConfig, _>(|config, _| config.paths = Some(paths.clone()))
    });
    hold_settings(&mut app, Some(dangerous_change()));
    app
}

fn held_is_answered(app: &mut Harness<'_>) -> bool {
    app.update(|_, cx| cx.global::<AgentConfig>().state.held.is_none())
}

fn settle_a_load(app: &mut Harness<'_>) {
    for _ in 0..5 {
        app.settle();
    }
}

#[gpui_kit::test]
fn enter_answers_the_held_strip_after_a_workbook_is_opened(cx: &mut TestAppContext) {
    let folder = tempfile::tempdir().unwrap();
    let mut app = with_the_held_strip_up(cx, &folder);
    app.update_in(|workspace, window, cx| {
        workspace.open_document(Workbook::new_empty().unwrap(), None, Vec::new(), window, cx);
    });
    app.settle();
    let before = app.update(|workspace, cx| workspace.grid.read(cx).selection());
    app.press("enter");
    let after = app.update(|workspace, cx| workspace.grid.read(cx).selection());
    assert!(
        held_is_answered(&mut app),
        "Enter answered the held settings"
    );
    assert_eq!(before, after, "Enter did not reach the grid");
}

#[gpui_kit::test]
fn enter_answers_the_held_strip_after_a_text_file_is_opened(cx: &mut TestAppContext) {
    let folder = tempfile::tempdir().unwrap();
    let notes = folder.path().join("notes.md");
    std::fs::write(&notes, "first line").unwrap();
    let mut app = with_the_held_strip_up(cx, &folder);
    app.update_in(|workspace, window, cx| workspace.open_path(notes, window, cx));
    settle_a_load(&mut app);
    assert!(app.update(|workspace, _| workspace.documents.shown_text().is_some()));
    app.press("enter");
    assert!(
        held_is_answered(&mut app),
        "Enter answered the held settings"
    );
    let (text, edited) = app.update(|workspace, cx| {
        let shown = workspace.documents.shown_text().unwrap();
        let pane = &workspace.text_panes.get(&shown.id).unwrap().pane;
        (pane.read(cx).text(cx).to_string(), shown.dirty)
    });
    assert_eq!(text, "first line");
    assert!(!edited);
}

#[gpui_kit::test]
fn enter_answers_the_held_strip_after_a_pdf_is_opened(cx: &mut TestAppContext) {
    let folder = tempfile::tempdir().unwrap();
    let paper = folder.path().join("paper.pdf");
    std::fs::write(&paper, "not read here").unwrap();
    let mut app = with_the_held_strip_up(cx, &folder);
    app.update_in(|workspace, window, cx| workspace.open_path(paper, window, cx));
    settle_a_load(&mut app);
    assert!(app.update(|workspace, _| workspace.documents.shown_pdf().is_some()));
    app.press("enter");
    assert!(
        held_is_answered(&mut app),
        "Enter answered the held settings"
    );
}

#[gpui_kit::test]
fn the_strip_hands_the_focus_to_a_password_field_that_arrived_while_it_was_up(
    cx: &mut TestAppContext,
) {
    let folder = tempfile::tempdir().unwrap();
    let paper = folder.path().join("paper.pdf");
    std::fs::write(&paper, "not read here").unwrap();
    let mut app = with_the_held_strip_up(cx, &folder);
    app.update_in(|workspace, window, cx| workspace.open_path(paper, window, cx));
    settle_a_load(&mut app);
    // In one step, so the answer about the real file cannot arrive in between.
    app.update_in(|workspace, window, cx| {
        let view = workspace.shown_pdf_view().expect("the PDF is on screen");
        let page = view.read(cx).focus_target(cx);
        view.update(cx, |view, cx| {
            let asked = Reply::Opened(Err(OpenError::PasswordRequired));
            view.on_reply(asked, window, cx)
        });
        let password = view.read(cx).focus_target(cx);
        assert_ne!(page, password);
        assert!(workspace.held_focus.is_focused(window));
        cx.update_global::<AgentConfig, _>(|config, _| config.state.held = None);
        workspace.on_settings_changed(window, cx);
        assert!(password.is_focused(window));
    });
}

#[gpui_kit::test]
fn a_press_on_a_link_of_whats_new_leaves_the_focus_on_the_notes(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, Workbook::new_empty().unwrap());
    app.update_in(|workspace, window, cx| {
        cx.update_global::<Updates, _>(|updates, _| {
            updates.load_notes(Notes::from_releases(vec![Note {
                version: Version::parse_bare("99.0.0").unwrap(),
                published: None,
                body: Some("A note".to_string()),
            }]))
        });
        workspace.show_whats_new(window, cx);
    });
    settle_a_load(&mut app);
    let notes = app.update(|workspace, cx| {
        let view = workspace.shown_notes_view().expect("the notes are shown");
        view.read(cx).focus_target()
    });
    assert!(app.is_focused(&notes));
    app.mouse_down_center("whats-new-link-0");
    assert!(app.is_focused(&notes));
}

#[gpui_kit::test]
fn the_strip_gives_the_focus_to_the_grid_when_the_text_that_was_shown_closes_over_a_workbook(
    cx: &mut TestAppContext,
) {
    let folder = tempfile::tempdir().unwrap();
    let notes = folder.path().join("notes.md");
    std::fs::write(&notes, "first line").unwrap();
    let mut app = with_the_held_strip_up(cx, &folder);
    app.update_in(|workspace, window, cx| workspace.open_path(notes, window, cx));
    settle_a_load(&mut app);
    let text = app.update(|workspace, _| workspace.documents.shown_id().unwrap());
    app.update_in(|workspace, window, cx| workspace.create_document(window, cx));
    app.update_in(|workspace, window, cx| workspace.switch_to(text, window, cx));
    settle_a_load(&mut app);
    assert!(app.update(|workspace, _| workspace.documents.shown_text().is_some()));
    app.update_in(|workspace, window, cx| workspace.close_active(window, cx));
    settle_a_load(&mut app);
    assert!(app.update(|workspace, _| workspace.documents.shown_text().is_none()));
    app.press("enter");
    assert!(
        held_is_answered(&mut app),
        "Enter answered the held settings"
    );
    let grid = grid_focus(&mut app);
    assert!(app.is_focused(&grid));
}

#[gpui_kit::test]
fn the_strip_hands_the_focus_to_the_grid_after_the_text_it_was_shown_over_is_closed(
    cx: &mut TestAppContext,
) {
    let folder = tempfile::tempdir().unwrap();
    let notes = folder.path().join("notes.md");
    std::fs::write(&notes, "first line").unwrap();
    cx.executor().allow_parking();
    let paths = SettingsPaths {
        folder: folder.path().to_path_buf(),
    };
    let mut app = Harness::open(cx, Workbook::new_empty().unwrap());
    app.update(|_, cx| {
        cx.update_global::<AgentConfig, _>(|config, _| config.paths = Some(paths.clone()))
    });
    app.update_in(|workspace, window, cx| workspace.open_path(notes, window, cx));
    settle_a_load(&mut app);
    let text = app.update(|workspace, _| workspace.documents.shown_id().unwrap());
    app.update_in(|workspace, window, cx| workspace.create_document(window, cx));
    app.update_in(|workspace, window, cx| workspace.switch_to(text, window, cx));
    settle_a_load(&mut app);
    hold_settings(&mut app, Some(dangerous_change()));
    app.update_in(|workspace, window, cx| {
        let shown = workspace.documents.shown_text().unwrap();
        let target = workspace
            .text_panes
            .get(&shown.id)
            .unwrap()
            .pane
            .read(cx)
            .focus_target(cx);
        window.focus(&target, cx);
    });
    app.update_in(|workspace, window, cx| workspace.close_active(window, cx));
    settle_a_load(&mut app);
    let strip = app.update(|workspace, _| workspace.held_focus.clone());
    app.update_in(|_, window, cx| window.focus(&strip, cx));
    app.press("enter");
    assert!(held_is_answered(&mut app));
    let grid = grid_focus(&mut app);
    assert!(app.is_focused(&grid));
}

fn the_review_bar_gives_the_focus_back_when_it_goes_away(
    cx: &mut TestAppContext,
    resolve: impl Action,
) {
    let mut app = with_a_pending_review(cx);
    let bar = app.update(|workspace, _| workspace.review_focus.clone());
    app.update_in(|_, window, cx| window.focus(&bar, cx));
    tab_into(&mut app, &bar);
    app.dispatch(resolve);
    let grid = grid_focus(&mut app);
    assert!(app.is_focused(&grid));
}

#[gpui_kit::test]
fn keeping_all_with_a_bar_button_focused_gives_the_grid_the_focus(cx: &mut TestAppContext) {
    the_review_bar_gives_the_focus_back_when_it_goes_away(cx, KeepAllAgentChanges);
}

#[gpui_kit::test]
fn rejecting_all_with_a_bar_button_focused_gives_the_grid_the_focus(cx: &mut TestAppContext) {
    the_review_bar_gives_the_focus_back_when_it_goes_away(cx, RejectAllAgentChanges);
}

#[gpui_kit::test]
fn the_review_popover_buttons_are_not_tab_stops_and_a_click_leaves_the_focus(
    cx: &mut TestAppContext,
) {
    let mut app = with_a_pending_review(cx);
    app.select("D9");
    assert!(app.drawn_bounds("review-reject").is_none());
    let without_popover = app.tab_stops();
    app.select("A1");
    focus_grid(&mut app);
    assert!(app.drawn_bounds("review-reject").is_some());
    assert_eq!(app.tab_stops(), without_popover);
    focus_grid(&mut app);
    let grid = grid_focus(&mut app);
    app.click_center("review-keep");
    assert!(app.is_focused(&grid));
}

#[gpui_kit::test]
fn a_click_on_the_find_close_closes_the_bar_and_the_grid_gets_the_focus_back(
    cx: &mut TestAppContext,
) {
    let mut app = Harness::open(cx, Workbook::new_empty().unwrap());
    app.dispatch(Replace);
    app.click_center("find-close");
    assert!(app.update(|workspace, _| workspace.find_bar().is_none()));
    let grid = grid_focus(&mut app);
    assert!(app.is_focused(&grid));
}

#[gpui_kit::test]
fn the_amber_bar_of_the_review_bar_has_the_height_of_the_bar(cx: &mut TestAppContext) {
    let mut app = with_a_pending_review(cx);
    let amber = app
        .drawn_bounds("review-amber")
        .expect("the amber bar is drawn");
    let buttons = app
        .drawn_bounds("review-keep-all")
        .expect("the bar is drawn");
    assert!(amber.size.height > buttons.size.height + px(8.0));
}

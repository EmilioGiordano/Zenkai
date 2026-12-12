use gpui_kit::{Action, BorrowAppContext, FocusHandle, Focusable, TestAppContext, px};
use zenkai_agent::settings::{HeldChange, Settings};
use zenkai_engine::{Engine, Workbook};
use zenkai_types::{CellPos, CellRef, SheetId};

use super::Severity;
use super::agent_review::AgentWrite;
use super::harness::Harness;
use crate::actions::{KeepAllAgentChanges, RejectAllAgentChanges, Replace};
use crate::agent_review::CellChange;
use crate::agent_settings::AgentConfig;
use crate::focus_ring::InputMode;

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
        };
        let changes = vec![change("A1", "1", "9"), change("B1", "2", "8")];
        workspace.record_agent_review(write, changes, cx);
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
fn the_find_close_is_the_last_tab_stop_of_the_bar_and_closes_it(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, Workbook::new_empty().unwrap());
    app.dispatch(Replace);
    let close = app.update(|workspace, _| {
        let document = workspace.documents.active().expect("a workbook is open");
        document
            .find
            .as_ref()
            .expect("Find is open")
            .close_focus
            .clone()
    });
    let mut presses = 0;
    while !app.is_focused(&close) && presses < 6 {
        app.press("tab");
        presses += 1;
    }
    assert_eq!(presses, 3, "Find, Replace, Replace all, then Close");
    app.press("tab");
    assert!(
        !app.is_focused(&close),
        "nothing in the bar comes after Close"
    );
    app.press("shift-tab");
    assert!(app.is_focused(&close));
    app.press("enter");
    assert!(app.update(|workspace, _| {
        workspace
            .documents
            .active()
            .is_some_and(|document| document.find.is_none())
    }));
    let grid = grid_focus(&mut app);
    assert!(app.is_focused(&grid));
}

#[gpui_kit::test]
fn a_press_on_replace_all_leaves_the_focus_in_the_find_field(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, Workbook::new_empty().unwrap());
    app.dispatch(Replace);
    let field = app.update(|workspace, cx| {
        let document = workspace.documents.active().expect("a workbook is open");
        document
            .find
            .as_ref()
            .expect("Find is open")
            .input
            .focus_handle(cx)
    });
    assert!(app.is_focused(&field));
    app.mouse_down_center("replace-all");
    assert!(app.is_focused(&field));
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

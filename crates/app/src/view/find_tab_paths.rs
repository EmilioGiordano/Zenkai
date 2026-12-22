use gpui_kit::{Focusable, TestAppContext};
use zenkai_engine::{Engine, Workbook};
use zenkai_types::{CellPos, SheetId};

use super::harness::Harness;
use crate::actions;
use crate::find::{Busy, Job, Running};

fn book() -> Workbook {
    let mut book = Workbook::new_empty().unwrap();
    let rows = vec![vec!["North".to_string()], vec!["north lead".to_string()]];
    book.set_inputs(SheetId(0), CellPos::default(), &rows)
        .unwrap();
    book
}

fn focused(app: &mut Harness<'_>) -> &'static str {
    app.update_in(|workspace, window, cx| {
        let bar = workspace.find_bar().unwrap();
        let focus = &bar.focus;
        [
            ("find what", bar.input.read(cx).focus_handle(cx)),
            ("replace with", bar.replace.read(cx).focus_handle(cx)),
            ("options", focus.options.clone()),
            ("within", focus.within.clone()),
            ("search", focus.search.clone()),
            ("look in", focus.look_in.clone()),
            ("match case", focus.match_case.clone()),
            ("match entire", focus.match_entire.clone()),
            ("replace all", focus.replace_all.clone()),
            ("replace", focus.replace_one.clone()),
            ("find all", focus.find_all.clone()),
            ("find next", focus.find_next.clone()),
            ("close", focus.close.clone()),
            ("results", focus.results.clone()),
        ]
        .into_iter()
        .find(|(_, handle)| handle.is_focused(window))
        .map_or("outside the bar", |(name, _)| name)
    })
}

// From Find what, one full turn each way lands on every control once, in `order`.
fn assert_cycle(app: &mut Harness<'_>, order: &[&'static str]) {
    app.update_in_window(|workspace, window, cx| workspace.focus_find_field(window, cx));
    assert_eq!(focused(app), order[0]);
    let mut forward = Vec::new();
    for _ in order {
        app.press("tab");
        forward.push(focused(app));
    }
    let mut expected = order.to_vec();
    expected.rotate_left(1);
    assert_eq!(forward, expected, "Tab");
    let mut backward = Vec::new();
    for _ in order {
        app.press("shift-tab");
        backward.push(focused(app));
    }
    let mut expected = order.to_vec();
    expected.reverse();
    assert_eq!(backward, expected, "Shift+Tab");
}

#[gpui_kit::test]
fn a_replacement_typed_after_tab_is_what_replace_all_writes(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, book());
    app.press("ctrl-h");
    app.type_text("north");
    app.press("tab");
    app.type_text("Upper");
    app.press("tab");
    app.press("tab");
    assert_eq!(focused(&mut app), "replace all");
    app.press("enter");
    assert_eq!(app.input("A1"), "Upper");
    assert_eq!(app.input("A2"), "Upper lead");
}

#[gpui_kit::test]
fn tab_in_replace_visits_the_fields_first_collapsed_and_expanded(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, book());
    app.press("ctrl-h");
    assert_cycle(&mut app, &["find what", "replace with", "options", "close"]);
    app.type_text("north");
    assert_cycle(
        &mut app,
        &[
            "find what",
            "replace with",
            "options",
            "replace all",
            "replace",
            "find all",
            "find next",
            "close",
        ],
    );
    app.dispatch(actions::ToggleFindOptions);
    assert_cycle(
        &mut app,
        &[
            "find what",
            "replace with",
            "options",
            "within",
            "search",
            "match case",
            "match entire",
            "replace all",
            "replace",
            "find all",
            "find next",
            "close",
        ],
    );
}

#[gpui_kit::test]
fn tab_in_find_reaches_every_control_and_the_results_list(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, book());
    app.press("ctrl-f");
    app.type_text("north");
    assert_cycle(
        &mut app,
        &["find what", "options", "find all", "find next", "close"],
    );
    app.dispatch(actions::ToggleFindOptions);
    app.dispatch(actions::FindAll);
    assert_cycle(
        &mut app,
        &[
            "find what",
            "options",
            "within",
            "search",
            "look in",
            "match case",
            "match entire",
            "find all",
            "find next",
            "close",
            "results",
        ],
    );
}

#[gpui_kit::test]
fn tab_in_a_read_only_replace_skips_what_cannot_be_used(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, book());
    app.update(|workspace, _| workspace.documents.active_mut().unwrap().read_only = true);
    app.press("ctrl-h");
    app.type_text("north");
    assert_cycle(
        &mut app,
        &["find what", "options", "find all", "find next", "close"],
    );
}

#[gpui_kit::test]
fn tab_in_replace_reaches_the_results_list(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, book());
    app.press("ctrl-h");
    app.type_text("north");
    app.dispatch(actions::FindAll);
    assert_cycle(
        &mut app,
        &[
            "find what",
            "replace with",
            "options",
            "replace all",
            "replace",
            "find all",
            "find next",
            "close",
            "results",
        ],
    );
}

#[gpui_kit::test]
fn tab_in_a_read_only_replace_walks_the_shown_options(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, book());
    app.update(|workspace, _| workspace.documents.active_mut().unwrap().read_only = true);
    app.press("ctrl-h");
    app.type_text("north");
    app.dispatch(actions::ToggleFindOptions);
    assert_cycle(
        &mut app,
        &[
            "find what",
            "options",
            "within",
            "search",
            "match case",
            "match entire",
            "find all",
            "find next",
            "close",
        ],
    );
}

#[gpui_kit::test]
fn tab_in_a_busy_bar_stays_on_cancel(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, book());
    app.press("ctrl-h");
    app.update(|workspace, cx| {
        let mut running = Running::started();
        running.busy = Busy::Shown;
        workspace.find_bar_mut().unwrap().job = Job::Searching(running);
        cx.notify();
    });
    app.update_in_window(|workspace, window, cx| {
        let close = workspace.find_bar().unwrap().focus.close.clone();
        window.focus(&close, cx);
    });
    app.press("tab");
    assert_eq!(focused(&mut app), "close");
    app.press("shift-tab");
    assert_eq!(focused(&mut app), "close");
}

// A popover's controls are tab stops too, and it stays open when Ctrl+H comes from inside it.
#[gpui_kit::test]
fn tab_stays_in_the_bar_with_the_font_color_popover_open(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, book());
    app.update_in_window(|workspace, window, cx| {
        let picker = workspace.colors.font.focus_handle(cx);
        window.focus(&picker, cx);
    });
    app.press("enter");
    let popover_open = |app: &mut Harness<'_>| {
        app.update(|workspace, cx| workspace.colors.font.read(cx).is_open())
    };
    assert!(popover_open(&mut app));
    app.press("ctrl-h");
    app.type_text("north");
    assert!(popover_open(&mut app));
    assert_cycle(
        &mut app,
        &[
            "find what",
            "replace with",
            "options",
            "replace all",
            "replace",
            "find all",
            "find next",
            "close",
        ],
    );
    assert!(popover_open(&mut app));
}

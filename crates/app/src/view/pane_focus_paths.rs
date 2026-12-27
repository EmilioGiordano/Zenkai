use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use gpui_kit::{FocusHandle, TestAppContext};
use zenkai_engine::{Engine, Workbook};
use zenkai_grid::EditMode;
use zenkai_types::{CellPos, SheetId};

use super::error_convert::{Conversion, ConversionPhase, ConversionSlot, ScanKind};
use super::harness::Harness;
use crate::actions;
use crate::agent_settings::AgentConfig;
use crate::focus_ring::InputMode;
use crate::pane_cycle::Pane;

const SHEET: SheetId = SheetId(0);

pub(super) fn numbers() -> Workbook {
    let mut book = Workbook::new_empty().unwrap();
    let rows: Vec<Vec<String>> = ["1", "2", ""].iter().map(|n| vec![n.to_string()]).collect();
    book.set_inputs(SHEET, CellPos::default(), &rows).unwrap();
    book
}

pub(super) fn three_sheets() -> Workbook {
    let mut book = numbers();
    book.add_sheet().unwrap();
    book.add_sheet().unwrap();
    book
}

fn middle_sheet_hidden() -> Workbook {
    let mut book = numbers();
    let middle = book.add_sheet().unwrap();
    book.add_sheet().unwrap();
    book.hide_sheet(middle).unwrap();
    book
}

pub(super) fn pane(app: &mut Harness<'_>) -> Option<Pane> {
    app.update_in_window(|workspace, window, cx| workspace.focused_pane(window, cx))
}

pub(super) fn in_grid(app: &mut Harness<'_>) {
    app.update_in_window(|workspace, window, cx| workspace.leave_pane(window, cx));
    assert_eq!(pane(app), Some(Pane::Grid));
}

pub(super) fn focused(app: &mut Harness<'_>) -> Option<FocusHandle> {
    app.update_in_window(|_, window, cx| window.focused(cx))
}

fn active_sheet(app: &mut Harness<'_>) -> Option<SheetId> {
    app.update(|workspace, _| workspace.active_sheet())
}

pub(super) fn press_f6_until(app: &mut Harness<'_>, target: Pane) {
    for _ in 0..7 {
        if pane(app) == Some(target) {
            return;
        }
        app.press("f6");
    }
    assert_eq!(pane(app), Some(target));
}

fn hide_the_formula_bar(app: &mut Harness<'_>) {
    app.update_app(|cx| {
        cx.global_mut::<AgentConfig>()
            .state
            .current
            .general
            .formula_bar = false;
    });
    app.settle();
}

#[gpui_kit::test]
fn f6_walks_the_panes_in_order_and_wraps_to_the_grid(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, numbers());
    in_grid(&mut app);
    for expected in [
        Pane::Toolbar,
        Pane::FormulaBar,
        Pane::SheetTabs,
        Pane::TitleBar,
        Pane::Grid,
        Pane::Toolbar,
    ] {
        app.press("f6");
        assert_eq!(pane(&mut app), Some(expected));
    }
}

#[gpui_kit::test]
fn shift_f6_walks_the_same_panes_backwards(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, numbers());
    in_grid(&mut app);
    for expected in [
        Pane::TitleBar,
        Pane::SheetTabs,
        Pane::FormulaBar,
        Pane::Toolbar,
        Pane::Grid,
        Pane::TitleBar,
    ] {
        app.press("shift-f6");
        assert_eq!(pane(&mut app), Some(expected));
    }
}

#[gpui_kit::test]
fn an_open_sidebar_is_a_stop_after_the_sheet_tabs_and_a_closed_one_is_never_opened(
    cx: &mut TestAppContext,
) {
    let mut app = Harness::open(cx, numbers());
    in_grid(&mut app);
    press_f6_until(&mut app, Pane::SheetTabs);
    app.press("f6");
    assert_eq!(pane(&mut app), Some(Pane::TitleBar));
    assert!(!app.update(|workspace, _| workspace.sidebar.visible));

    app.dispatch(actions::ToggleSidebar);
    in_grid(&mut app);
    press_f6_until(&mut app, Pane::SheetTabs);
    app.press("f6");
    assert_eq!(pane(&mut app), Some(Pane::Sidebar));
    app.press("f6");
    assert_eq!(pane(&mut app), Some(Pane::TitleBar));
    app.press("shift-f6");
    assert_eq!(pane(&mut app), Some(Pane::Sidebar));
}

#[gpui_kit::test]
fn a_hidden_formula_bar_is_skipped_in_both_directions(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, numbers());
    hide_the_formula_bar(&mut app);
    in_grid(&mut app);
    for expected in [Pane::Toolbar, Pane::SheetTabs, Pane::TitleBar, Pane::Grid] {
        app.press("f6");
        assert_eq!(pane(&mut app), Some(expected));
    }
    for expected in [Pane::TitleBar, Pane::SheetTabs, Pane::Toolbar, Pane::Grid] {
        app.press("shift-f6");
        assert_eq!(pane(&mut app), Some(expected));
    }
}

#[gpui_kit::test]
fn escape_returns_to_the_grid_from_every_stop(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, numbers());
    app.dispatch(actions::ToggleSidebar);
    for stop in [
        Pane::Toolbar,
        Pane::FormulaBar,
        Pane::SheetTabs,
        Pane::Sidebar,
        Pane::TitleBar,
    ] {
        in_grid(&mut app);
        press_f6_until(&mut app, stop);
        app.press("escape");
        assert_eq!(pane(&mut app), Some(Pane::Grid), "from {stop:?}");
    }
}

#[gpui_kit::test]
fn f6_does_nothing_inside_the_find_bar(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, numbers());
    app.dispatch(actions::Find);
    assert_eq!(pane(&mut app), None);
    let before = focused(&mut app);
    app.press("f6");
    app.press("shift-f6");
    assert_eq!(pane(&mut app), None);
    assert!(focused(&mut app) == before);
}

#[gpui_kit::test]
fn f6_does_nothing_inside_a_dialog(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, numbers());
    app.select("A1:A3");
    app.dispatch(actions::FillSeries);
    assert_eq!(pane(&mut app), None);
    let before = focused(&mut app);
    app.press("f6");
    app.press("shift-f6");
    assert_eq!(pane(&mut app), None);
    assert!(focused(&mut app) == before);
}

#[gpui_kit::test]
fn left_and_right_on_the_sheet_tabs_switch_sheets_and_stop_at_the_ends(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, three_sheets());
    in_grid(&mut app);
    press_f6_until(&mut app, Pane::SheetTabs);
    app.press("left");
    assert_eq!(active_sheet(&mut app), Some(SheetId(0)));
    for expected in [1, 2, 2] {
        app.press("right");
        assert_eq!(active_sheet(&mut app), Some(SheetId(expected)));
        assert_eq!(pane(&mut app), Some(Pane::SheetTabs));
    }
    app.press("left");
    assert_eq!(active_sheet(&mut app), Some(SheetId(1)));
    assert_eq!(pane(&mut app), Some(Pane::SheetTabs));
}

#[gpui_kit::test]
fn the_sheet_tabs_step_over_a_hidden_sheet(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, middle_sheet_hidden());
    in_grid(&mut app);
    press_f6_until(&mut app, Pane::SheetTabs);
    app.press("right");
    assert_eq!(active_sheet(&mut app), Some(SheetId(2)));
    app.press("left");
    assert_eq!(active_sheet(&mut app), Some(SheetId(0)));
}

#[gpui_kit::test]
fn the_sheet_tabs_do_nothing_with_one_visible_sheet(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, numbers());
    in_grid(&mut app);
    press_f6_until(&mut app, Pane::SheetTabs);
    app.press("right");
    app.press("left");
    assert_eq!(active_sheet(&mut app), Some(SheetId(0)));
    assert_eq!(pane(&mut app), Some(Pane::SheetTabs));
}

#[gpui_kit::test]
fn tab_wraps_inside_the_formula_bar_and_inside_the_sheet_tabs(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, numbers());
    in_grid(&mut app);
    press_f6_until(&mut app, Pane::FormulaBar);
    let name_box = focused(&mut app);
    app.press("tab");
    assert_eq!(pane(&mut app), Some(Pane::FormulaBar));
    assert!(focused(&mut app) != name_box);
    app.press("tab");
    assert!(focused(&mut app) == name_box);
    app.press("shift-tab");
    assert_eq!(pane(&mut app), Some(Pane::FormulaBar));
    assert!(focused(&mut app) != name_box);

    press_f6_until(&mut app, Pane::SheetTabs);
    let strip = focused(&mut app);
    app.press("tab");
    assert_eq!(pane(&mut app), Some(Pane::SheetTabs));
    assert!(focused(&mut app) != strip);
    app.press("tab");
    assert!(focused(&mut app) == strip);
}

#[gpui_kit::test]
fn tab_and_shift_tab_never_leave_the_toolbar(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, numbers());
    in_grid(&mut app);
    press_f6_until(&mut app, Pane::Toolbar);
    let first = focused(&mut app);
    app.press("shift-tab");
    assert_eq!(pane(&mut app), Some(Pane::Toolbar));
    let last = focused(&mut app);
    assert!(last != first);
    app.press("tab");
    assert!(focused(&mut app) == first);
    for _ in 0..80 {
        app.press("tab");
        assert_eq!(pane(&mut app), Some(Pane::Toolbar));
    }
    for _ in 0..80 {
        app.press("shift-tab");
        assert_eq!(pane(&mut app), Some(Pane::Toolbar));
    }
}

#[gpui_kit::test]
fn f6_while_typing_in_a_cell_enters_the_text_and_moves_on(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, numbers());
    in_grid(&mut app);
    app.update_in_window(|workspace, _, cx| {
        workspace.grid.update(cx, |grid, cx| {
            grid.begin_edit(CellPos::default(), "42".into(), 2, EditMode::Edit, cx)
        })
    });
    app.press("f6");
    assert_eq!(app.input("A1"), "42");
    assert_eq!(pane(&mut app), Some(Pane::Toolbar));
    app.undo();
    assert_eq!(app.input("A1"), "1");
}

#[gpui_kit::test]
fn f6_while_editing_in_the_formula_bar_enters_the_text_and_moves_on(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, numbers());
    in_grid(&mut app);
    press_f6_until(&mut app, Pane::FormulaBar);
    app.press("tab");
    app.press("enter");
    assert!(app.update(|workspace, _| workspace.formula_bar.is_some()));
    app.update_in_window(|workspace, window, cx| {
        if let Some(bar) = &workspace.formula_bar {
            bar.input
                .update(cx, |input, cx| input.set_value("9", window, cx));
        }
    });
    app.press("f6");
    assert_eq!(app.input("A1"), "9");
    assert!(app.update(|workspace, _| workspace.formula_bar.is_none()));
    assert_eq!(pane(&mut app), Some(Pane::SheetTabs));
    app.undo();
    assert_eq!(app.input("A1"), "1");
}

#[gpui_kit::test]
fn typing_on_the_idle_formula_input_starts_editing_and_enter_enters_it_in_one_step(
    cx: &mut TestAppContext,
) {
    let mut app = Harness::open(cx, numbers());
    in_grid(&mut app);
    press_f6_until(&mut app, Pane::FormulaBar);
    app.press("tab");
    assert!(app.update(|workspace, _| workspace.formula_bar.is_none()));
    app.type_text("7");
    assert_eq!(bar_text(&mut app).as_deref(), Some("17"));
    assert_eq!(app.input("A1"), "1");
    app.press("enter");
    assert_eq!(bar_text(&mut app), None);
    assert_eq!(app.input("A1"), "17");
    app.undo();
    assert_eq!(app.input("A1"), "1");
}

#[gpui_kit::test]
fn every_stop_draws_its_ring_for_the_keyboard_only(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, numbers());
    app.dispatch(actions::ToggleSidebar);
    in_grid(&mut app);
    for stop in [Pane::FormulaBar, Pane::SheetTabs, Pane::Sidebar] {
        press_f6_until(&mut app, stop);
        assert_eq!(app.input_mode(), InputMode::Keyboard);
        assert!(app.rings_drawn() > 0, "{stop:?} draws no ring for a key");
        app.set_input_mode(InputMode::Pointer);
        assert_eq!(app.rings_drawn(), 0, "{stop:?} draws a ring for a click");
        app.set_input_mode(InputMode::Keyboard);
    }
}

#[gpui_kit::test]
fn both_color_pickers_of_the_toolbar_draw_a_ring_for_the_keyboard_only(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, numbers());
    in_grid(&mut app);
    press_f6_until(&mut app, Pane::Toolbar);
    let first = focused(&mut app);
    let mut ringed = 0;
    for _ in 0..80 {
        if app.rings_drawn() > 0 {
            ringed += 1;
            app.set_input_mode(InputMode::Pointer);
            assert_eq!(app.rings_drawn(), 0);
            app.set_input_mode(InputMode::Keyboard);
        }
        app.press("tab");
        if focused(&mut app) == first {
            break;
        }
    }
    assert!(focused(&mut app) == first);
    assert_eq!(ringed, 2);
}

#[gpui_kit::test]
fn after_a_click_on_the_plus_the_keys_go_to_the_new_sheet(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, numbers());
    app.click_center("add-sheet");
    assert_eq!(active_sheet(&mut app), Some(SheetId(1)));
    assert_eq!(pane(&mut app), Some(Pane::Grid));
    app.type_text("7");
    app.press("enter");
    assert_eq!(app.input("A1"), "7");
    assert_eq!(
        app.with_workbook(|workbook, _| workbook.sheets().len()),
        2,
        "Enter pressed the button again"
    );
}

fn start_cell_edit(app: &mut Harness<'_>, text: &str) {
    let text = text.to_string();
    app.update_in_window(move |workspace, _, cx| {
        workspace.grid.update(cx, |grid, cx| {
            grid.begin_edit(CellPos::default(), text, 2, EditMode::Edit, cx)
        })
    });
}

fn editor_text(app: &mut Harness<'_>) -> Option<String> {
    app.update(|workspace, cx| {
        workspace
            .grid
            .read(cx)
            .editor()
            .map(|editor| editor.text.clone())
    })
}

fn make_read_only(app: &mut Harness<'_>) {
    app.update(|workspace, _| {
        if let Some(document) = workspace.documents.active_mut() {
            document.read_only = true;
        }
    });
}

fn start_a_job_that_blocks_editing(app: &mut Harness<'_>) {
    app.update(|workspace, _| {
        let Some(document) = workspace.documents.active() else {
            return;
        };
        let conversion = Conversion {
            document: document.id,
            sheet: SHEET,
            slot: ConversionSlot::new(),
            mark: document.edit_mark(),
            cancel: Arc::new(AtomicBool::new(false)),
            request: 0,
            phase: ConversionPhase::Scanning,
            kind: ScanKind::Convert,
        };
        workspace.conversion = Some(conversion);
    });
}

fn bar_text(app: &mut Harness<'_>) -> Option<String> {
    app.update(|workspace, cx| {
        workspace
            .formula_bar
            .as_ref()
            .map(|bar| bar.input.read(cx).value().to_string())
    })
}

#[gpui_kit::test]
fn f6_in_a_cell_edit_of_a_workbook_turned_read_only_writes_nothing_and_keeps_the_draft(
    cx: &mut TestAppContext,
) {
    let mut app = Harness::open(cx, numbers());
    in_grid(&mut app);
    start_cell_edit(&mut app, "42");
    make_read_only(&mut app);
    app.press("f6");
    assert_eq!(app.input("A1"), "1");
    assert_eq!(editor_text(&mut app).as_deref(), Some("42"));
    assert_eq!(pane(&mut app), Some(Pane::Grid));
}

#[gpui_kit::test]
fn f6_in_a_cell_edit_while_a_job_blocks_editing_writes_nothing_and_keeps_the_draft(
    cx: &mut TestAppContext,
) {
    let mut app = Harness::open(cx, numbers());
    in_grid(&mut app);
    start_cell_edit(&mut app, "42");
    start_a_job_that_blocks_editing(&mut app);
    app.press("f6");
    assert_eq!(app.input("A1"), "1");
    assert_eq!(editor_text(&mut app).as_deref(), Some("42"));
    assert_eq!(pane(&mut app), Some(Pane::Grid));
}

#[gpui_kit::test]
fn f6_in_the_formula_bar_of_a_workbook_turned_read_only_writes_nothing_and_keeps_the_bar(
    cx: &mut TestAppContext,
) {
    let mut app = Harness::open(cx, numbers());
    in_grid(&mut app);
    press_f6_until(&mut app, Pane::FormulaBar);
    app.press("tab");
    app.press("enter");
    app.update_in_window(|workspace, window, cx| {
        if let Some(bar) = &workspace.formula_bar {
            bar.input
                .update(cx, |input, cx| input.set_value("9", window, cx));
        }
    });
    make_read_only(&mut app);
    app.press("f6");
    assert_eq!(app.input("A1"), "1");
    assert_eq!(bar_text(&mut app).as_deref(), Some("9"));
    assert_eq!(pane(&mut app), Some(Pane::FormulaBar));
}

#[gpui_kit::test]
fn f6_in_the_formula_bar_while_a_job_blocks_editing_writes_nothing_and_keeps_the_bar(
    cx: &mut TestAppContext,
) {
    let mut app = Harness::open(cx, numbers());
    in_grid(&mut app);
    press_f6_until(&mut app, Pane::FormulaBar);
    app.press("tab");
    app.press("enter");
    app.update_in_window(|workspace, window, cx| {
        if let Some(bar) = &workspace.formula_bar {
            bar.input
                .update(cx, |input, cx| input.set_value("9", window, cx));
        }
    });
    start_a_job_that_blocks_editing(&mut app);
    app.press("f6");
    assert_eq!(app.input("A1"), "1");
    assert_eq!(bar_text(&mut app).as_deref(), Some("9"));
    assert_eq!(pane(&mut app), Some(Pane::FormulaBar));
}

#[gpui_kit::test]
fn enter_on_the_idle_formula_input_of_a_read_only_workbook_opens_nothing(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, numbers());
    in_grid(&mut app);
    press_f6_until(&mut app, Pane::FormulaBar);
    app.press("tab");
    make_read_only(&mut app);
    app.press("enter");
    assert_eq!(bar_text(&mut app), None);
    assert_eq!(pane(&mut app), Some(Pane::FormulaBar));
}

#[gpui_kit::test]
fn enter_on_the_idle_formula_input_opens_the_bar_with_the_caret_at_the_end(
    cx: &mut TestAppContext,
) {
    let mut app = Harness::open(cx, numbers());
    in_grid(&mut app);
    press_f6_until(&mut app, Pane::FormulaBar);
    app.press("tab");
    app.press("enter");
    assert_eq!(bar_text(&mut app).as_deref(), Some("1"));
    app.type_text("5");
    assert_eq!(bar_text(&mut app).as_deref(), Some("15"));
}

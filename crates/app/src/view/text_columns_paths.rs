use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use gpui_kit::{FocusHandle, Focusable as _, TestAppContext, px};
use zenkai_engine::{ColumnFormat, Engine, ImportDateOrder, Qualifier, Workbook};
use zenkai_types::{CellPos, SheetId};

use super::harness::{Harness, window_area};
use super::text_columns::{Phase, Session, Step};
use super::text_columns_step_three::column_line;
use crate::actions;

const SHEET: SheetId = SheetId(0);
const DIALOG: &str = "text-columns-dialog";

fn lines(values: &[&str]) -> Workbook {
    let mut book = Workbook::new_empty().unwrap();
    let rows: Vec<Vec<String>> = values.iter().map(|value| vec![value.to_string()]).collect();
    book.set_inputs(SHEET, CellPos::default(), &rows).unwrap();
    book
}

fn people() -> Workbook {
    lines(&["ana,10", "pepe,1230", "pepon,430"])
}

struct Stops {
    dialog: FocusHandle,
    format: FocusHandle,
    date_order: FocusHandle,
    columns: FocusHandle,
    destination: FocusHandle,
    advanced: FocusHandle,
    cancel: FocusHandle,
    back: FocusHandle,
    next: FocusHandle,
    finish: FocusHandle,
    qualifier: FocusHandle,
    delimiters: FocusHandle,
    other_check: FocusHandle,
    other: FocusHandle,
    consecutive: FocusHandle,
    preview: FocusHandle,
    ruler: FocusHandle,
}

fn stops(app: &mut Harness<'_>) -> Stops {
    app.update(|workspace, cx| match &workspace.text_columns {
        Session::Open(wizard) => Stops {
            dialog: wizard.focus.clone(),
            format: wizard.format_focus.clone(),
            date_order: wizard.date_order_focus.clone(),
            columns: wizard.columns_focus.clone(),
            destination: wizard.destination_text.focus_handle(cx),
            advanced: wizard.advanced_focus.clone(),
            cancel: wizard.cancel_focus.clone(),
            back: wizard.back_focus.clone(),
            next: wizard.next_focus.clone(),
            finish: wizard.finish_focus.clone(),
            qualifier: wizard.qualifier_focus.clone(),
            delimiters: wizard.tab_focus.clone(),
            other_check: wizard.other_check_focus.clone(),
            other: wizard.other.focus_handle(cx),
            consecutive: wizard.consecutive_focus.clone(),
            preview: wizard.preview_focus.clone(),
            ruler: wizard.ruler_focus.clone(),
        },
        Session::Idle => panic!("the wizard is not open"),
    })
}

pub(super) fn open_wizard(app: &mut Harness<'_>, range: &str) {
    app.select(range);
    app.dispatch(actions::TextToColumns);
}

pub(super) fn to_step(app: &mut Harness<'_>, step: Step) {
    while app.update(|workspace, _| match &workspace.text_columns {
        Session::Open(wizard) => wizard.step != step,
        Session::Idle => panic!("the wizard is not open"),
    }) {
        app.dispatch(actions::TextToColumnsNext);
    }
}

fn selected_column(app: &mut Harness<'_>) -> usize {
    app.update(|workspace, _| match &workspace.text_columns {
        Session::Open(wizard) => wizard.selected_column,
        Session::Idle => panic!("the wizard is not open"),
    })
}

fn list_is_open(app: &mut Harness<'_>) -> bool {
    app.update(|workspace, _| match &workspace.text_columns {
        Session::Open(wizard) => wizard.open_list.is_some(),
        Session::Idle => false,
    })
}

fn qualifier(app: &mut Harness<'_>) -> Qualifier {
    app.update(|workspace, _| match &workspace.text_columns {
        Session::Open(wizard) => wizard.qualifier,
        Session::Idle => panic!("the wizard is not open"),
    })
}

fn format_of_first_column(app: &mut Harness<'_>) -> ColumnFormat {
    app.update(|workspace, _| match &workspace.text_columns {
        Session::Open(wizard) => wizard.format(0),
        Session::Idle => panic!("the wizard is not open"),
    })
}

fn assert_tab_order(app: &mut Harness<'_>, order: &[(&str, &FocusHandle)]) {
    let (first, handle) = order[0];
    assert!(app.is_focused(handle), "the step starts on {first}");
    for (name, handle) in &order[1..] {
        app.press("tab");
        assert!(app.is_focused(handle), "Tab goes to {name}");
    }
    app.press("tab");
    assert!(app.is_focused(handle), "Tab wraps around to {first}");
}

#[gpui_kit::test]
fn step_three_tabs_through_format_table_destination_advanced_and_the_buttons(
    cx: &mut TestAppContext,
) {
    let mut app = Harness::open(cx, people());
    open_wizard(&mut app, "A1:A3");
    to_step(&mut app, Step::Three);
    let stops = stops(&mut app);
    assert_tab_order(
        &mut app,
        &[
            ("the data format", &stops.format),
            ("the result columns", &stops.columns),
            ("the destination", &stops.destination),
            ("Advanced", &stops.advanced),
            ("Cancel", &stops.cancel),
            ("Back", &stops.back),
            ("Finish", &stops.finish),
        ],
    );
}

#[gpui_kit::test]
fn step_three_tabs_to_the_date_order_only_while_date_is_the_picked_format(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, people());
    open_wizard(&mut app, "A1:A3");
    to_step(&mut app, Step::Three);
    app.dispatch(actions::TextToColumnsFormatDate);
    let stops = stops(&mut app);
    assert_tab_order(
        &mut app,
        &[
            ("the data format", &stops.format),
            ("the date order", &stops.date_order),
            ("the result columns", &stops.columns),
            ("the destination", &stops.destination),
            ("Advanced", &stops.advanced),
            ("Cancel", &stops.cancel),
            ("Back", &stops.back),
            ("Finish", &stops.finish),
        ],
    );
    app.dispatch(actions::TextToColumnsFormatText);
    app.press("shift-tab");
    assert!(app.is_focused(&stops.finish));
    for _ in 0..5 {
        app.press("shift-tab");
    }
    assert!(app.is_focused(&stops.columns));
    app.press("shift-tab");
    assert!(
        app.is_focused(&stops.format),
        "with Text picked the date order is out of the Tab order"
    );
}

#[gpui_kit::test]
fn the_first_step_skips_the_dimmed_back_button(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, people());
    open_wizard(&mut app, "A1:A3");
    let stops = stops(&mut app);
    assert!(!app.is_focused(&stops.back));
    app.press("tab");
    app.press("tab");
    assert!(app.is_focused(&stops.cancel), "preview, then Cancel");
    app.press("tab");
    assert!(
        app.is_focused(&stops.next),
        "Cancel is followed by Next: Back is dimmed and not a stop"
    );
    app.press("tab");
    assert!(app.is_focused(&stops.finish));
}

fn many_columns() -> Workbook {
    let rows: Vec<String> = (0..30).map(|row| format!("a{row},b,c,d")).collect();
    let rows: Vec<&str> = rows.iter().map(String::as_str).collect();
    lines(&rows)
}

#[gpui_kit::test]
fn the_result_table_is_one_stop_that_picks_columns_with_the_arrows_and_scrolls_with_up_and_down(
    cx: &mut TestAppContext,
) {
    let mut app = Harness::open(cx, many_columns());
    open_wizard(&mut app, "A1:A30");
    to_step(&mut app, Step::Three);
    let stops = stops(&mut app);
    app.press("tab");
    assert!(app.is_focused(&stops.columns));
    assert_eq!(selected_column(&mut app), 0);
    app.press("right");
    assert_eq!(selected_column(&mut app), 1);
    app.press("end");
    assert_eq!(selected_column(&mut app), 3);
    app.press("right");
    assert_eq!(selected_column(&mut app), 3, "the last column is the end");
    app.press("home");
    assert_eq!(selected_column(&mut app), 0);
    app.press("left");
    assert_eq!(
        selected_column(&mut app),
        0,
        "the first column is the start"
    );
    app.press("right");
    app.press("down");
    app.press("down");
    assert_eq!(
        selected_column(&mut app),
        1,
        "Up and Down scroll the rows, they do not pick a column"
    );
    let scrolled = app.update(|workspace, _| match &workspace.text_columns {
        Session::Open(wizard) => wizard.columns_scroll.offset().y,
        Session::Idle => px(0.0),
    });
    assert!(scrolled < px(0.0), "Down scrolled the rows: {scrolled:?}");
    app.press("up");
    app.press("up");
    app.press("up");
    let top = app.update(|workspace, _| match &workspace.text_columns {
        Session::Open(wizard) => wizard.columns_scroll.offset().y,
        Session::Idle => px(0.0),
    });
    assert_eq!(top, px(0.0), "Up scrolls back to the first row");
}

#[gpui_kit::test]
fn the_text_qualifier_list_opens_picks_and_closes_only_itself_on_escape(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, people());
    open_wizard(&mut app, "A1:A3");
    to_step(&mut app, Step::Two);
    let stops = stops(&mut app);
    app.click_center("ttc-qualifier");
    assert!(list_is_open(&mut app), "a click opens the list");
    assert!(app.is_focused(&stops.qualifier));
    app.press("down");
    app.press("enter");
    assert!(!list_is_open(&mut app), "Enter picks and closes");
    assert_eq!(qualifier(&mut app), Qualifier::SingleQuote);
    assert!(app.is_focused(&stops.qualifier));

    app.press("alt-down");
    assert!(list_is_open(&mut app), "Alt+Down opens the list");
    app.press("end");
    app.press("enter");
    assert_eq!(qualifier(&mut app), Qualifier::None, "End goes to the last");

    app.press("down");
    assert!(list_is_open(&mut app), "Down opens the list too");
    app.press("home");
    app.press("escape");
    assert!(!list_is_open(&mut app), "Esc closes the list");
    assert!(
        app.update(|workspace, _| workspace.text_columns_open()),
        "the first Esc leaves the wizard open"
    );
    assert_eq!(
        qualifier(&mut app),
        Qualifier::None,
        "Esc picks nothing: the highlighted item is not taken"
    );
    app.press("escape");
    assert!(
        !app.update(|workspace, _| workspace.text_columns_open()),
        "the second Esc closes the wizard"
    );
}

#[gpui_kit::test]
fn the_date_order_list_picks_an_order_only_while_date_is_the_picked_format(
    cx: &mut TestAppContext,
) {
    let mut app = Harness::open(cx, people());
    open_wizard(&mut app, "A1:A3");
    to_step(&mut app, Step::Three);
    app.click_center("ttc-date-order");
    assert!(
        !list_is_open(&mut app),
        "the dimmed date order does not open"
    );

    app.dispatch(actions::TextToColumnsFormatDate);
    let stops = stops(&mut app);
    app.click_center("ttc-date-order");
    assert!(list_is_open(&mut app));
    assert!(app.is_focused(&stops.date_order));
    app.press("end");
    app.press("enter");
    assert_eq!(
        format_of_first_column(&mut app),
        ColumnFormat::Date(ImportDateOrder::Ydm)
    );
    assert!(!list_is_open(&mut app));

    app.press("alt-down");
    app.press("home");
    app.press("escape");
    assert!(!list_is_open(&mut app));
    assert_eq!(
        format_of_first_column(&mut app),
        ColumnFormat::Date(ImportDateOrder::Ydm),
        "Esc keeps the order that was picked"
    );
    assert!(app.update(|workspace, _| workspace.text_columns_open()));
}

#[gpui_kit::test]
fn a_click_outside_an_open_list_closes_it_and_does_not_reach_what_is_under_it(
    cx: &mut TestAppContext,
) {
    let mut app = Harness::open(cx, people());
    open_wizard(&mut app, "A1:A3");
    to_step(&mut app, Step::Three);
    app.dispatch(actions::TextToColumnsFormatDate);
    app.click_center("ttc-date-order");
    assert!(list_is_open(&mut app));
    app.click_center("ttc-format-skip");
    assert!(!list_is_open(&mut app), "the click closed the list");
    assert!(
        matches!(format_of_first_column(&mut app), ColumnFormat::Date(_)),
        "and did not pick Skip under it"
    );
}

fn assert_step_is_drawn_inside_the_window_at_520(app: &mut Harness<'_>) {
    let panel = app
        .drawn_bounds(DIALOG)
        .unwrap_or_else(|| panic!("{DIALOG} is not drawn"));
    assert!(
        panel.is_contained_within(&window_area()),
        "the wizard is at {panel:?}, outside the window {:?}",
        window_area()
    );
    assert!(
        (panel.size.width - px(520.0)).abs() < px(1.0),
        "the wizard is {:?} wide",
        panel.size.width
    );
}

#[gpui_kit::test]
fn every_step_of_the_wizard_is_drawn_inside_the_window_and_520_pixels_wide(
    cx: &mut TestAppContext,
) {
    let mut app = Harness::open(cx, many_columns());
    open_wizard(&mut app, "A1:A30");
    assert_step_is_drawn_inside_the_window_at_520(&mut app);
    app.dispatch(actions::TextToColumnsFixed);
    to_step(&mut app, Step::Two);
    assert_step_is_drawn_inside_the_window_at_520(&mut app);
    app.dispatch(actions::TextToColumnsBack);
    app.dispatch(actions::TextToColumnsDelimited);
    to_step(&mut app, Step::Two);
    assert_step_is_drawn_inside_the_window_at_520(&mut app);
    to_step(&mut app, Step::Three);
    assert_step_is_drawn_inside_the_window_at_520(&mut app);
    app.dispatch(actions::TextToColumnsAdvanced);
    let advanced = app.drawn_bounds("text-columns-advanced").expect("drawn");
    assert!(advanced.is_contained_within(&window_area()));
}

fn assert_shift_tab_order(app: &mut Harness<'_>, order: &[(&str, &FocusHandle)]) {
    let (first, handle) = order[0];
    assert!(app.is_focused(handle), "the walk starts on {first}");
    for (name, handle) in &order[1..] {
        app.press("shift-tab");
        assert!(app.is_focused(handle), "Shift+Tab goes to {name}");
    }
}

#[gpui_kit::test]
fn step_two_tabs_through_the_delimiters_other_qualifier_preview_and_the_buttons(
    cx: &mut TestAppContext,
) {
    let mut app = Harness::open(cx, people());
    open_wizard(&mut app, "A1:A3");
    to_step(&mut app, Step::Two);
    let stops = stops(&mut app);
    assert_tab_order(
        &mut app,
        &[
            ("the delimiters", &stops.delimiters),
            ("the Other box", &stops.other_check),
            ("the Other field", &stops.other),
            ("Treat consecutive", &stops.consecutive),
            ("the text qualifier", &stops.qualifier),
            ("the preview", &stops.preview),
            ("Cancel", &stops.cancel),
            ("Back", &stops.back),
            ("Next", &stops.next),
            ("Finish", &stops.finish),
        ],
    );
}

#[gpui_kit::test]
fn step_two_with_fixed_widths_tabs_through_the_ruler_preview_and_the_buttons(
    cx: &mut TestAppContext,
) {
    let mut app = Harness::open(cx, people());
    open_wizard(&mut app, "A1:A3");
    app.dispatch(actions::TextToColumnsFixed);
    to_step(&mut app, Step::Two);
    let stops = stops(&mut app);
    assert_tab_order(
        &mut app,
        &[
            ("the ruler", &stops.ruler),
            ("the preview", &stops.preview),
            ("Cancel", &stops.cancel),
            ("Back", &stops.back),
            ("Next", &stops.next),
            ("Finish", &stops.finish),
        ],
    );
}

#[gpui_kit::test]
fn shift_tab_wraps_from_the_data_format_to_finish_and_back_through_the_date_order(
    cx: &mut TestAppContext,
) {
    let mut app = Harness::open(cx, people());
    open_wizard(&mut app, "A1:A3");
    to_step(&mut app, Step::Three);
    app.dispatch(actions::TextToColumnsFormatDate);
    let stops = stops(&mut app);
    assert_shift_tab_order(
        &mut app,
        &[
            ("the data format", &stops.format),
            ("Finish", &stops.finish),
            ("Back", &stops.back),
            ("Cancel", &stops.cancel),
            ("Advanced", &stops.advanced),
            ("the destination", &stops.destination),
            ("the result columns", &stops.columns),
            ("the date order", &stops.date_order),
            ("the data format", &stops.format),
        ],
    );
}

#[gpui_kit::test]
fn an_open_list_is_gone_after_next_back_and_advanced(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, people());
    open_wizard(&mut app, "A1:A3");
    to_step(&mut app, Step::Two);
    app.click_center("ttc-qualifier");
    assert!(list_is_open(&mut app));
    app.dispatch(actions::TextToColumnsNext);
    assert!(!list_is_open(&mut app), "Next closes the list");
    assert!(app.drawn_bounds("ttc-qualifier-list").is_none());
    app.dispatch(actions::TextToColumnsBack);
    app.click_center("ttc-qualifier");
    assert!(list_is_open(&mut app));
    app.dispatch(actions::TextToColumnsBack);
    assert!(!list_is_open(&mut app), "Back closes the list");
    app.dispatch(actions::TextToColumnsNext);
    app.dispatch(actions::TextToColumnsNext);
    app.dispatch(actions::TextToColumnsFormatDate);
    app.click_center("ttc-date-order");
    assert!(list_is_open(&mut app));
    app.dispatch(actions::TextToColumnsAdvanced);
    assert!(!list_is_open(&mut app), "Advanced closes the list");
    assert!(app.drawn_bounds("ttc-date-order-list").is_none());
}

#[gpui_kit::test]
fn an_open_list_is_gone_when_the_format_or_the_column_changes(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, people());
    open_wizard(&mut app, "A1:A3");
    to_step(&mut app, Step::Three);
    app.dispatch(actions::TextToColumnsFormatDate);
    app.click_center("ttc-date-order");
    assert!(list_is_open(&mut app));
    app.dispatch(actions::TextToColumnsFormatText);
    assert!(!list_is_open(&mut app), "a format change closes the list");
    app.dispatch(actions::TextToColumnsFormatDate);
    app.click_center("ttc-date-order");
    app.dispatch(actions::TextToColumnsNextColumn);
    assert!(!list_is_open(&mut app), "a column change closes the list");
}

fn wide_lines() -> Workbook {
    let rows: Vec<String> = (0..30)
        .map(|row| format!("r{row},bb,cc,dd,ee,ff,gg,hh,ii,jj"))
        .collect();
    let rows: Vec<&str> = rows.iter().map(String::as_str).collect();
    lines(&rows)
}

#[gpui_kit::test]
fn the_preview_draws_the_rows_it_scrolls_to(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, many_columns());
    open_wizard(&mut app, "A1:A30");
    app.dispatch(actions::TextToColumnsFixed);
    to_step(&mut app, Step::Two);
    let stops = stops(&mut app);
    app.press("tab");
    assert!(app.is_focused(&stops.preview));
    assert!(app.drawn_bounds("ttc-row-29").is_none());
    for _ in 0..14 {
        app.press("down");
    }
    assert!(
        app.drawn_bounds("ttc-row-29").is_some(),
        "the rows the arrows scrolled to are drawn"
    );
}

#[gpui_kit::test]
fn the_result_headers_stay_while_the_rows_scroll_and_follow_the_horizontal_scroll(
    cx: &mut TestAppContext,
) {
    let mut app = Harness::open(cx, wide_lines());
    open_wizard(&mut app, "A1:A30");
    to_step(&mut app, Step::Three);
    app.press("tab");
    let before = app
        .drawn_bounds("ttc-column-0")
        .expect("the headers are drawn");
    for _ in 0..6 {
        app.press("down");
    }
    let scrolled = app.drawn_bounds("ttc-column-0").expect("the headers stay");
    assert_eq!(
        scrolled.top(),
        before.top(),
        "the rows scrolled, not the headers"
    );
    assert!(
        app.drawn_bounds("ttc-row-0").is_none(),
        "the rows did scroll"
    );
    app.press("end");
    let moved = app
        .drawn_bounds("ttc-column-0")
        .expect("the first header is drawn");
    assert!(
        moved.left() < before.left(),
        "the headers follow the horizontal scroll: {moved:?} against {before:?}"
    );
}

fn number_at(app: &mut Harness<'_>, a1: &str) -> Option<f64> {
    app.with_workbook(|workbook, sheet| workbook.cell(sheet, CellPos::parse_a1(a1).unwrap()).number)
}

#[gpui_kit::test]
fn the_single_quote_picked_in_the_combobox_splits_the_cells_and_one_undo_takes_them_back(
    cx: &mut TestAppContext,
) {
    let mut app = Harness::open(cx, lines(&["c,'a,b'", "f,'d,e'"]));
    open_wizard(&mut app, "A1:A2");
    to_step(&mut app, Step::Two);
    app.click_center("ttc-qualifier");
    app.press("down");
    app.press("enter");
    assert_eq!(qualifier(&mut app), Qualifier::SingleQuote);
    to_step(&mut app, Step::Three);
    app.dispatch(actions::TextToColumnsFinish);
    assert_eq!(app.input("A1"), "c");
    assert_eq!(app.input("B1"), "a,b");
    assert_eq!(app.input("A2"), "f");
    assert_eq!(app.input("B2"), "d,e");
    app.undo();
    assert_eq!(app.input("A1"), "c,'a,b'");
    assert_eq!(app.input("B1"), "");
    assert_eq!(app.input("A2"), "f,'d,e'");
}

#[gpui_kit::test]
fn the_date_order_picked_in_the_combobox_decides_the_dates_and_one_undo_takes_them_back(
    cx: &mut TestAppContext,
) {
    let mut app = Harness::open(cx, lines(&["01/02/2026,x", "03/04/2026,y"]));
    open_wizard(&mut app, "A1:A2");
    to_step(&mut app, Step::Three);
    app.dispatch(actions::TextToColumnsFormatDate);
    app.click_center("ttc-date-order");
    app.press("home");
    app.press("down");
    app.press("enter");
    assert_eq!(
        format_of_first_column(&mut app),
        ColumnFormat::Date(ImportDateOrder::Dmy)
    );
    app.dispatch(actions::TextToColumnsFinish);
    assert_eq!(number_at(&mut app, "A1"), Some(46054.0), "1 February 2026");
    assert_eq!(number_at(&mut app, "A2"), Some(46115.0), "3 April 2026");
    assert_eq!(app.input("B1"), "x");
    app.undo();
    assert_eq!(app.input("A1"), "01/02/2026,x");
    assert_eq!(number_at(&mut app, "A1"), None);
    assert_eq!(app.input("B1"), "");
}

#[gpui_kit::test]
fn tab_and_shift_tab_during_a_scan_keep_the_focus_in_the_dialog_and_escape_still_cancels(
    cx: &mut TestAppContext,
) {
    let mut app = Harness::open(cx, people());
    open_wizard(&mut app, "A1:A3");
    to_step(&mut app, Step::Three);
    app.dispatch(actions::TextToColumnsFormatDate);
    let stops = stops(&mut app);
    let cancel = Arc::new(AtomicBool::new(false));
    let scan_cancel = Arc::clone(&cancel);
    app.update(|workspace, cx| {
        if let Session::Open(wizard) = &mut workspace.text_columns {
            wizard.phase = Phase::Scanning;
            wizard.cancel = scan_cancel;
        }
        cx.notify();
    });
    for keys in ["tab", "tab", "shift-tab", "shift-tab", "shift-tab"] {
        app.press(keys);
        assert!(
            app.is_focused(&stops.dialog),
            "{keys} during a scan stays on the dialog"
        );
    }
    app.press("escape");
    assert!(cancel.load(Ordering::Relaxed), "Esc cancels the scan");
}

#[gpui_kit::test]
fn a_scan_that_finds_every_column_skipped_returns_to_editing_with_the_columns_focused(
    cx: &mut TestAppContext,
) {
    let mut app = Harness::open(cx, people());
    open_wizard(&mut app, "A1:A3");
    to_step(&mut app, Step::Three);
    let stops = stops(&mut app);
    app.dispatch(actions::TextToColumnsFormatSkip);
    app.dispatch(actions::TextToColumnsNextColumn);
    app.dispatch(actions::TextToColumnsFormatSkip);
    app.dispatch(actions::TextToColumnsFinish);
    let (phase, all_skipped) = app.update(|workspace, _| match &workspace.text_columns {
        Session::Open(wizard) => (wizard.phase, wizard.all_skipped),
        Session::Idle => panic!("the wizard is closed"),
    });
    assert!(all_skipped, "the refusal is shown");
    assert_eq!(phase, Phase::Editing, "the wizard is not left scanning");
    assert!(app.is_focused(&stops.columns));
    assert_eq!(app.input("A1"), "ana,10", "nothing was written");
}

#[gpui_kit::test]
fn the_live_line_names_the_column_and_its_format(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, people());
    open_wizard(&mut app, "A1:A3");
    to_step(&mut app, Step::Three);
    let line = |app: &mut Harness<'_>| {
        app.update(|workspace, _| match &workspace.text_columns {
            Session::Open(wizard) => column_line(wizard),
            Session::Idle => panic!("the wizard is not open"),
        })
    };
    assert_eq!(line(&mut app), "Column 1 of 2: General");
    app.dispatch(actions::TextToColumnsFormatDate);
    assert_eq!(line(&mut app), "Column 1 of 2: Date: MDY");
}

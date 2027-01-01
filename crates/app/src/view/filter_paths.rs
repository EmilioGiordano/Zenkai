use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use gpui_kit::{Action, TestAppContext};
use tracing::span::{Attributes, Id};
use tracing_subscriber::layer::{Context, Layer, SubscriberExt};
use tracing_subscriber::registry::Registry;
use zenkai_engine::{Engine, Workbook};
use zenkai_grid::{FilterBar, Layout};
use zenkai_types::{CellPos, ColIdx, Language, Range, RowIdx, SheetId, ShownValues};

use super::Workspace;
use super::harness::Harness;
use crate::actions;
use crate::document::Document;

const SHEET: SheetId = SheetId(0);
const CITIES: u32 = 20;

// A header and `rows` rows whose second column cycles through twenty cities, filtered to
// the first one: one row in twenty stays shown.
fn filtered_cities(rows: u32) -> Workbook {
    let mut book = Workbook::new_empty().unwrap();
    let mut cells = vec![vec!["Id".to_string(), "City".to_string()]];
    for row in 1..=rows {
        cells.push(vec![row.to_string(), format!("City{:02}", row % CITIES)]);
    }
    book.set_inputs(SHEET, CellPos::default(), &cells).unwrap();
    let last = CellPos::new(RowIdx::clamped(rows.into()), ColIdx::clamped(1));
    book.toggle_auto_filter(SHEET, Range::new(CellPos::default(), last))
        .unwrap();
    let shown = ShownValues {
        values: vec!["City00".to_string()],
        blanks: false,
    };
    book.set_column_filter(SHEET, ColIdx::clamped(1), Some(shown))
        .unwrap();
    book
}

fn row_hidden(app: &mut Harness<'_>, row: u32) -> bool {
    app.update(|workspace, cx| {
        let layout = workspace.grid.read(cx).layout();
        layout.row_height(RowIdx::clamped(row.into())) == 0.0
    })
}

fn edit_count(workspace: &Workspace) -> Option<u64> {
    workspace.documents.active().map(Document::edit_count)
}

#[gpui_kit::test]
fn ok_on_a_filter_list_left_as_it_opened_does_not_filter_again(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, filtered_cities(40));
    assert!(row_hidden(&mut app, 2));
    let before = app.update(|workspace, _| edit_count(workspace));
    app.select("B1");
    app.dispatch(actions::OpenFilterList);
    assert!(app.update(|workspace, _| workspace.filter_list.is_some()));
    app.dispatch(actions::FilterListConfirm);
    app.update(|workspace, _| {
        assert!(workspace.filter_list.is_none());
        assert!(workspace.filter_job.is_none());
        assert_eq!(edit_count(workspace), before);
    });
    assert!(row_hidden(&mut app, 2));
    app.undo();
    assert!(!row_hidden(&mut app, 2));
}

#[gpui_kit::test]
fn a_filter_written_through_the_workspace_moves_the_edit_count(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, filtered_cities(40));
    let before = app.update(|workspace, _| edit_count(workspace));
    app.select("B1");
    app.dispatch(actions::ClearAllFilters);
    assert!(!row_hidden(&mut app, 2));
    let after = app.update(|workspace, _| edit_count(workspace));
    assert!(after > before);
}

#[derive(Clone, Default)]
struct HiddenIndexBuilds(Arc<AtomicUsize>);

impl<S: tracing::Subscriber> Layer<S> for HiddenIndexBuilds {
    fn on_new_span(&self, attributes: &Attributes<'_>, _: &Id, _: Context<'_, S>) {
        if attributes.metadata().name() == "hidden_rows_index" {
            self.0.fetch_add(1, Ordering::Relaxed);
        }
    }
}

// Addresses of what the sheet view built; a rebuild allocates new ones while the old are alive.
fn sheet_view_addresses(app: &mut Harness<'_>) -> (usize, Option<usize>) {
    app.update(|workspace, cx| {
        let grid = workspace.grid.read(cx);
        let layout = std::ptr::from_ref::<Layout>(grid.layout()) as usize;
        let filter = grid
            .filter()
            .map(|bar| std::ptr::from_ref::<FilterBar>(bar) as usize);
        (layout, filter)
    })
}

#[gpui_kit::test]
fn a_wheel_step_on_a_filtered_sheet_reads_shown_rows_and_rebuilds_nothing(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, filtered_cities(2_000));
    let built = sheet_view_addresses(&mut app);
    let builds = HiddenIndexBuilds::default();
    let _counting = tracing::subscriber::set_default(Registry::default().with(builds.clone()));

    app.wheel_down_over("grid", 2.0);

    assert_eq!(sheet_view_addresses(&mut app), built);
    assert_eq!(builds.0.load(Ordering::Relaxed), 0);
    app.update(|workspace, cx| {
        let grid = workspace.grid.read(cx);
        assert_eq!(grid.view_state().top, RowIdx::clamped(120));
        let ranges = grid.cached_ranges();
        assert!(!ranges.is_empty());
        let rows = ranges
            .iter()
            .flat_map(|range| range.start.row.get()..=range.end.row.get());
        for row in rows {
            assert!(grid.layout().row_height(RowIdx::clamped(row.into())) > 0.0);
        }
    });

    app.dispatch(actions::ClearAllFilters);
    assert!(builds.0.load(Ordering::Relaxed) > 0);
}

fn hidden_rows_drawn(app: &mut Harness<'_>, rows: u32) -> Vec<u32> {
    (1..=rows).filter(|row| row_hidden(app, *row)).collect()
}

#[gpui_kit::test]
fn changing_and_clearing_a_filter_draws_the_right_rows_and_comes_back(cx: &mut TestAppContext) {
    const ROWS: u32 = 60;
    let mut book = filtered_cities(ROWS);
    book.set_inputs(
        SHEET,
        CellPos::parse_a1("D1").unwrap(),
        &[vec!["=SUBTOTAL(103,A2:A61)".to_string()]],
    )
    .unwrap();
    // A row the filter shows, hidden by hand until the filter is cleared.
    book.set_rows_hidden(SHEET, Range::parse_a1("A41").unwrap(), true)
        .unwrap();
    let mut app = Harness::open(cx, book);
    let all_but =
        |shown: &[u32]| -> Vec<u32> { (1..=ROWS).filter(|row| !shown.contains(row)).collect() };
    let first = all_but(&[20, 60]);
    let changed = all_but(&[5, 25, 45]);
    assert_eq!(hidden_rows_drawn(&mut app, ROWS), first);
    assert_eq!(number_at(&mut app, "D1"), Some(2.0));

    app.select("B1");
    app.dispatch(actions::OpenFilterList);
    app.type_text("city05");
    // Past the wait for more typing before the list searches.
    app.advance(std::time::Duration::from_millis(500));
    app.press("enter");
    assert!(app.update(|workspace, _| workspace.filter_list.is_none()));
    assert_eq!(hidden_rows_drawn(&mut app, ROWS), changed);

    app.select("B1");
    app.dispatch(actions::ClearAllFilters);
    assert!(hidden_rows_drawn(&mut app, ROWS).is_empty());
    assert_eq!(number_at(&mut app, "D1"), Some(60.0));
    app.undo();
    assert_eq!(hidden_rows_drawn(&mut app, ROWS), changed);
    assert_eq!(number_at(&mut app, "D1"), Some(3.0));
    app.undo();
    assert_eq!(hidden_rows_drawn(&mut app, ROWS), first);
    assert_eq!(number_at(&mut app, "D1"), Some(2.0));
    app.dispatch(actions::Redo);
    app.dispatch(actions::Redo);
    assert!(hidden_rows_drawn(&mut app, ROWS).is_empty());
    assert_eq!(number_at(&mut app, "D1"), Some(60.0));
}

#[gpui_kit::test]
fn a_filter_applied_from_its_list_shows_a_matching_row_hidden_by_hand(cx: &mut TestAppContext) {
    const ROWS: u32 = 40;
    let mut book = filtered_cities(ROWS);
    book.clear_filters(SHEET).unwrap();
    book.set_rows_hidden(SHEET, Range::parse_a1("A26").unwrap(), true)
        .unwrap();
    let mut app = Harness::open(cx, book);
    assert_eq!(hidden_rows_drawn(&mut app, ROWS), [25]);
    app.select("B1");
    app.dispatch(actions::OpenFilterList);
    app.type_text("city05");
    app.advance(std::time::Duration::from_millis(500));
    app.press("enter");
    let shown: Vec<u32> = (1..=ROWS)
        .filter(|row| !row_hidden(&mut app, *row))
        .collect();
    assert_eq!(shown, [5, 25]);
    app.undo();
    assert_eq!(hidden_rows_drawn(&mut app, ROWS), [25]);
}

#[gpui_kit::test]
fn a_date_is_found_by_the_month_name_its_cells_show(cx: &mut TestAppContext) {
    let mut book = Workbook::new_empty().unwrap();
    let rows = ["Day", "2026-01-01", "2026-02-01", "2026-03-01"].map(|day| vec![day.to_string()]);
    book.set_inputs(SHEET, CellPos::default(), &rows).unwrap();
    book.set_number_format(SHEET, Range::parse_a1("A2:A4").unwrap(), "d-mmm")
        .unwrap();
    book.toggle_auto_filter(SHEET, Range::parse_a1("A1:A4").unwrap())
        .unwrap();
    let mut app = Harness::open(cx, book);
    app.update(|workspace, _| {
        let document = workspace.documents.active().unwrap();
        let mut workbook = document.workbook_mut().unwrap();
        workbook.set_display_language(Language::Spanish);
    });
    app.select("A1");
    app.dispatch(actions::OpenFilterList);
    app.type_text("ene");
    app.advance(std::time::Duration::from_millis(500));
    app.press("enter");
    assert!(app.update(|workspace, _| workspace.filter_list.is_none()));
    assert_eq!(hidden_rows_drawn(&mut app, 3), [2, 3]);
    app.undo();
    assert!(hidden_rows_drawn(&mut app, 3).is_empty());
}

fn filtered_amounts() -> Workbook {
    let mut book = Workbook::new_empty().unwrap();
    let rows: Vec<Vec<String>> = [
        ["Group", "Amount"],
        ["keep", "10"],
        ["drop", "100"],
        ["keep", "20"],
        ["drop", "200"],
        ["drop", "300"],
    ]
    .iter()
    .map(|row| row.iter().map(ToString::to_string).collect())
    .collect();
    book.set_inputs(SHEET, CellPos::default(), &rows).unwrap();
    book.toggle_auto_filter(SHEET, Range::parse_a1("A1:B6").unwrap())
        .unwrap();
    let shown = ShownValues {
        values: vec!["keep".to_string()],
        blanks: false,
    };
    book.set_column_filter(SHEET, ColIdx::clamped(0), Some(shown))
        .unwrap();
    book
}

fn number_at(app: &mut Harness<'_>, a1: &str) -> Option<f64> {
    app.with_workbook(|workbook, sheet| workbook.cell(sheet, CellPos::parse_a1(a1).unwrap()).number)
}

fn assert_filtered_autosum(
    app: &mut Harness<'_>,
    selection: &str,
    action: impl Action,
    expected_formula: &str,
    expected_value: f64,
) {
    app.select(selection);
    app.dispatch(action);
    assert_eq!(app.input("B7"), expected_formula);
    let got = number_at(app, "B7").unwrap_or(f64::NAN);
    assert!(
        (got - expected_value).abs() < 1e-9,
        "{expected_formula}: {got} != {expected_value}"
    );
    app.undo();
    assert_eq!(app.input("B7"), "");
}

#[gpui_kit::test]
fn autosum_on_a_filtered_list_writes_subtotal_for_every_kind_and_undoes(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, filtered_amounts());
    assert_filtered_autosum(
        &mut app,
        "B2:B6",
        actions::AutoSum,
        "=SUBTOTAL(109,B2:B6)",
        30.0,
    );
    assert_filtered_autosum(
        &mut app,
        "B2:B6",
        actions::AutoSumAverage,
        "=SUBTOTAL(101,B2:B6)",
        15.0,
    );
    assert_filtered_autosum(
        &mut app,
        "B2:B6",
        actions::AutoSumCountNumbers,
        "=SUBTOTAL(102,B2:B6)",
        2.0,
    );
    assert_filtered_autosum(
        &mut app,
        "B2:B6",
        actions::AutoSumMax,
        "=SUBTOTAL(104,B2:B6)",
        20.0,
    );
    assert_filtered_autosum(
        &mut app,
        "B2:B6",
        actions::AutoSumMin,
        "=SUBTOTAL(105,B2:B6)",
        10.0,
    );
    assert_filtered_autosum(
        &mut app,
        "B1:B1048576",
        actions::AutoSumMax,
        "=SUBTOTAL(104,B1:B6)",
        20.0,
    );
}

#[gpui_kit::test]
fn autosum_proposal_on_a_single_cell_below_a_filtered_list_writes_subtotal(
    cx: &mut TestAppContext,
) {
    let mut app = Harness::open(cx, filtered_amounts());
    app.select("B7");
    app.dispatch(actions::AutoSumMax);
    app.update(|workspace, cx| {
        let editor = workspace.grid.read(cx).editor().expect("editor is open");
        assert_eq!(editor.text, "=SUBTOTAL(104,B2:B6)");
        assert_eq!(editor.caret, editor.text.len());
    });
    app.press("enter");
    assert_eq!(app.input("B7"), "=SUBTOTAL(104,B2:B6)");
    assert_eq!(number_at(&mut app, "B7"), Some(20.0));
    app.undo();
    assert_eq!(app.input("B7"), "");
}

#[gpui_kit::test]
fn autosum_without_hidden_filter_rows_keeps_plain_functions(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, filtered_amounts());
    app.select("A1");
    app.dispatch(actions::ClearAllFilters);
    app.select("A3");
    app.dispatch(actions::HideRows);
    app.select("B2:B6");
    app.dispatch(actions::AutoSumMax);
    assert_eq!(app.input("B7"), "=MAX(B2:B6)");
    assert_eq!(number_at(&mut app, "B7"), Some(300.0));
    app.undo();
    assert_eq!(app.input("B7"), "");

    let mut all_shown = filtered_amounts();
    all_shown
        .set_column_filter(
            SHEET,
            ColIdx::clamped(0),
            Some(ShownValues {
                values: vec!["keep".to_string(), "drop".to_string()],
                blanks: false,
            }),
        )
        .unwrap();
    let mut app = Harness::open(cx, all_shown);
    app.select("B2:B6");
    app.dispatch(actions::AutoSum);
    assert_eq!(app.input("B7"), "=SUM(B2:B6)");
    assert_eq!(number_at(&mut app, "B7"), Some(630.0));
    app.undo();
    assert_eq!(app.input("B7"), "");
}

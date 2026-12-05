use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use gpui_kit::TestAppContext;
use tracing::span::{Attributes, Id};
use tracing_subscriber::layer::{Context, Layer, SubscriberExt};
use tracing_subscriber::registry::Registry;
use zenkai_engine::{Engine, Workbook};
use zenkai_grid::{FilterBar, Layout};
use zenkai_types::{CellPos, ColIdx, Range, RowIdx, SheetId, ShownValues};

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

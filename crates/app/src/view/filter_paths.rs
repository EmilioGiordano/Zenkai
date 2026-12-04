use gpui_kit::TestAppContext;
use zenkai_engine::{Engine, Workbook};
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

fn generation(workspace: &Workspace) -> Option<u64> {
    workspace.documents.active().map(Document::generation)
}

#[gpui_kit::test]
fn ok_on_a_filter_list_left_as_it_opened_does_not_filter_again(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, filtered_cities(40));
    assert!(row_hidden(&mut app, 2));
    let before = app.update(|workspace, _| generation(workspace));
    app.select("B1");
    app.dispatch(actions::OpenFilterList);
    assert!(app.update(|workspace, _| workspace.filter_list.is_some()));
    app.dispatch(actions::FilterListConfirm);
    app.update(|workspace, _| {
        assert!(workspace.filter_list.is_none());
        assert!(workspace.filter_job.is_none());
        assert_eq!(generation(workspace), before);
    });
    assert!(row_hidden(&mut app, 2));
    app.undo();
    assert!(!row_hidden(&mut app, 2));
}

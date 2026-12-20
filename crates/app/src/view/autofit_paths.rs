use gpui_kit::TestAppContext;
use zenkai_engine::{Engine, Workbook, open_xlsx};
use zenkai_types::{DEFAULT_ROW_HEIGHT, RowIdx};

use super::harness::Harness;
use crate::actions;
use crate::autofit::MAX_AUTOFIT_CELLS;

const ROWS: u32 = 100_000;

fn wrapped_rows_beside_merged_values() -> Workbook {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("rows.xlsx");
    let mut source = rust_xlsxwriter::Workbook::new();
    let sheet = source.add_worksheet();
    let wrap = rust_xlsxwriter::Format::new().set_text_wrap();
    let plain = rust_xlsxwriter::Format::new();
    for row in 0..ROWS {
        sheet
            .write_string_with_format(row, 0, "first\nsecond", &wrap)
            .unwrap();
        sheet.merge_range(row, 1, row, 2, "value", &plain).unwrap();
    }
    source.save(&path).unwrap();
    open_xlsx(&path).unwrap().workbook
}

fn row_pixels(app: &mut Harness<'_>, row: u32) -> f32 {
    app.with_workbook(|workbook, sheet| {
        workbook.row_sizes(sheet, &[RowIdx::clamped(i64::from(row))])[0].pixels
    })
}

#[gpui_kit::test]
fn auto_fit_row_height_fits_every_row_past_the_old_cell_cap(cx: &mut TestAppContext) {
    assert!(2 * ROWS as usize > MAX_AUTOFIT_CELLS);
    let mut app = Harness::open(cx, wrapped_rows_beside_merged_values());
    app.select("A1:A100000");
    app.dispatch(actions::AutoFitRowHeight);
    for row in [0, 49_999, 50_000, ROWS - 1] {
        assert!(row_pixels(&mut app, row) > DEFAULT_ROW_HEIGHT, "row {row}");
    }
    app.undo();
    assert_eq!(row_pixels(&mut app, ROWS - 1), DEFAULT_ROW_HEIGHT);
}

use gpui_kit::TestAppContext;
use zenkai_engine::{Engine, Workbook};
use zenkai_types::{CellPos, SheetId};

use super::harness::Harness;

const SHEET: SheetId = SheetId(0);
const COLUMN_A: &str = "A1:A1048576";
const COLUMN_B: &str = "B1:B1048576";
const WHOLE_SHEET: &str = "A1:XFD1048576";

fn at(a1: &str) -> CellPos {
    CellPos::parse_a1(a1).unwrap()
}

// A handful of filled cells down to the last row: the sheet is as tall as any, not as full.
fn tall() -> Workbook {
    let mut book = Workbook::new_empty().unwrap();
    for (cell, text) in [
        ("A1", "1"),
        ("B1", "10"),
        ("A2", "text"),
        ("A600000", "2"),
        ("B600000", "=1/0"),
        ("A1048576", "4"),
        ("B1048576", "20"),
    ] {
        book.set_input(SHEET, at(cell), text).unwrap();
    }
    book
}

fn totals(app: &mut Harness<'_>) -> Option<(u64, f64)> {
    app.update(|workspace, _| workspace.stats.map(|stats| (stats.count, stats.sum)))
}

#[gpui_kit::test]
fn a_whole_column_over_a_million_rows_has_totals(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, tall());
    app.select_areas(&[COLUMN_A]);
    assert_eq!(totals(&mut app), Some((4, 7.0)));
}

#[gpui_kit::test]
fn several_whole_columns_over_a_million_rows_have_totals(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, tall());
    app.select_areas(&[COLUMN_A, COLUMN_B, "A1:XFD1"]);
    assert_eq!(totals(&mut app), Some((9, 48.0)));
}

#[gpui_kit::test]
fn the_whole_sheet_over_a_million_rows_has_totals(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, tall());
    app.select_areas(&[WHOLE_SHEET]);
    assert_eq!(totals(&mut app), Some((7, 37.0)));
}

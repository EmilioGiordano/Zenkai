// The sort commands over rows that do not show, as measured in Excel 16 (#1142).

use gpui_kit::TestAppContext;
use rust_xlsxwriter::{Workbook as Source, Worksheet};
use zenkai_engine::{Engine, Workbook, open_xlsx};
use zenkai_i18n::t;
use zenkai_types::{CellPos, Range, RowIdx, SheetId};

use super::harness::Harness;
use crate::actions;

const SHEET: SheetId = SheetId(0);

fn book_of(rows: &[[&str; 2]]) -> Workbook {
    let inputs: Vec<Vec<String>> = rows
        .iter()
        .map(|row| row.iter().map(ToString::to_string).collect())
        .collect();
    let mut book = Workbook::new_empty().unwrap();
    book.set_inputs(SHEET, CellPos::default(), &inputs).unwrap();
    book
}

// Keys 5 to 1 in A1:A5 and r1 to r5 in B1:B5, with rows 3 and 4 hidden.
fn opened(write: impl FnOnce(&mut Worksheet)) -> Workbook {
    let mut source = Source::new();
    let sheet = source.add_worksheet();
    for row in 0..5u32 {
        sheet.write_number(row, 0, 5 - row).unwrap();
        sheet.write_string(row, 1, format!("r{}", row + 1)).unwrap();
    }
    write(sheet);
    for row in [2, 3] {
        sheet.set_row_hidden(row).unwrap();
    }
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("hidden.xlsx");
    source.save(&path).unwrap();
    open_xlsx(&path).unwrap().workbook
}

fn records(app: &mut Harness<'_>, rows: u32) -> Vec<String> {
    (1..=rows)
        .map(|row| {
            ["A", "B"]
                .map(|column| app.input(&format!("{column}{row}")))
                .join(" ")
        })
        .collect()
}

#[gpui_kit::test]
fn an_array_formula_over_hidden_rows_refuses_the_sort(cx: &mut TestAppContext) {
    let book = opened(|sheet| {
        sheet
            .write_array_formula(2, 1, 3, 1, "{=ROW(L1:L2)}")
            .unwrap();
    });
    let mut app = Harness::open(cx, book);
    let before = records(&mut app, 5);
    app.select("A1:B5");
    app.dispatch(actions::SortAscending);
    assert_eq!(app.notice_texts(), [t!("notice.array_cells_kept")]);
    assert_eq!(records(&mut app, 5), before);
}

#[gpui_kit::test]
fn an_array_formula_hidden_right_under_the_titles_refuses_the_sort(cx: &mut TestAppContext) {
    let book = opened(|sheet| {
        sheet.write_string(0, 0, "Key").unwrap();
        sheet
            .write_array_formula(1, 1, 2, 1, "{=ROW(L1:L2)}")
            .unwrap();
        sheet.set_row_hidden(1).unwrap();
        sheet.write_number(5, 0, 0).unwrap();
    });
    let mut app = Harness::open(cx, book);
    let before = records(&mut app, 6);
    app.select("A1:B6");
    app.dispatch(actions::SortAscending);
    assert_eq!(app.notice_texts(), [t!("notice.array_cells_kept")]);
    assert_eq!(records(&mut app, 6), before);
}

#[gpui_kit::test]
fn a_merge_over_a_hidden_row_refuses_the_sort(cx: &mut TestAppContext) {
    let book = opened(|sheet| {
        sheet
            .merge_range(2, 1, 2, 2, "r3", &rust_xlsxwriter::Format::new())
            .unwrap();
    });
    let mut app = Harness::open(cx, book);
    let before = records(&mut app, 5);
    app.select("A1:C5");
    app.dispatch(actions::SortAscending);
    assert_eq!(app.notice_texts().len(), 1);
    assert_eq!(records(&mut app, 5), before);
}

#[gpui_kit::test]
fn a_row_of_no_height_stays_in_place_in_a_sort(cx: &mut TestAppContext) {
    let rows = [
        ["5", "r1"],
        ["4", "r2"],
        ["3", "r3"],
        ["2", "r4"],
        ["1", "r5"],
    ];
    let mut book = book_of(&rows);
    book.set_row_height(SHEET, RowIdx::clamped(1), 0.0).unwrap();
    let mut app = Harness::open(cx, book);
    app.select("A1:B5");
    app.dispatch(actions::SortAscending);
    assert_eq!(
        records(&mut app, 5),
        ["1 r5", "4 r2", "2 r4", "3 r3", "5 r1"]
    );
    app.dispatch(actions::Undo);
    assert_eq!(
        records(&mut app, 5),
        ["5 r1", "4 r2", "3 r3", "2 r4", "1 r5"]
    );
}

#[gpui_kit::test]
fn the_titles_are_guessed_from_the_rows_hidden_by_hand_too(cx: &mut TestAppContext) {
    let titles = ["Key", "Record"];
    let records_below = [["4", "r1"], ["3", "r2"], ["2", "r3"], ["1", "r4"]];
    for (above, hidden, sorted) in [
        (
            vec![titles],
            "A1",
            vec!["Key Record", "1 r4", "2 r3", "3 r2", "4 r1"],
        ),
        (
            vec![["internal", "x"], titles],
            "A1",
            vec!["internal x", "1 r4", "2 r3", "3 r2", "4 r1", "Key Record"],
        ),
        (
            vec![titles, ["none", "r0"]],
            "A2",
            vec!["1 r4", "none r0", "2 r3", "3 r2", "4 r1", "Key Record"],
        ),
        (
            vec![titles, ["5", "r0"]],
            "A2",
            vec!["Key Record", "5 r0", "1 r4", "2 r3", "3 r2", "4 r1"],
        ),
    ] {
        let rows = [above, records_below.to_vec()].concat();
        let mut book = book_of(&rows);
        let hidden = Range::parse_a1(hidden).unwrap();
        book.set_rows_hidden(SHEET, hidden, true).unwrap();
        let mut app = Harness::open(cx, book);
        app.select(&format!("A1:B{}", rows.len()));
        app.dispatch(actions::SortAscending);
        assert_eq!(records(&mut app, rows.len() as u32), sorted);
    }
}

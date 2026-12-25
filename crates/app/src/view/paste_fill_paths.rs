use gpui_kit::TestAppContext;
use zenkai_engine::{Engine, Workbook};
use zenkai_i18n::t;
use zenkai_types::{CellPos, ColIdx, Range, RowIdx, SheetId, ShownValues, ValueKind};

use super::harness::Harness;
use crate::actions;

const SHEET: SheetId = SheetId(0);

fn at(a1: &str) -> CellPos {
    CellPos::parse_a1(a1).unwrap()
}

fn book_with(cells: &[(&str, &str)]) -> Workbook {
    let mut book = Workbook::new_empty().unwrap();
    for (cell, text) in cells {
        book.set_input(SHEET, at(cell), text).unwrap();
    }
    book
}

fn inputs(app: &mut Harness<'_>, cells: &[&str]) -> Vec<String> {
    cells.iter().map(|cell| app.input(cell)).collect()
}

fn selected(app: &mut Harness<'_>) -> Range {
    app.update(|workspace, cx| workspace.grid.read(cx).selection().range())
}

fn range(a1: &str) -> Range {
    Range::parse_a1(a1).unwrap()
}

#[gpui_kit::test]
fn one_copied_cell_fills_every_cell_of_the_selection_and_keeps_it(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, book_with(&[("A1", "7")]));
    app.select("A1");
    app.dispatch(actions::Copy);
    app.select("C3:C5");
    app.dispatch(actions::Paste);
    assert_eq!(
        inputs(&mut app, &["C2", "C3", "C4", "C5", "C6"]),
        ["", "7", "7", "7", ""]
    );
    assert_eq!(selected(&mut app), range("C3:C5"));
}

#[gpui_kit::test]
fn a_block_tiles_over_a_selection_that_holds_it_a_whole_number_of_times(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, book_with(&[("A1", "1"), ("B1", "2")]));
    app.select("A1:B1");
    app.dispatch(actions::Copy);
    app.select("D2:G3");
    app.dispatch(actions::Paste);
    let cells = ["D2", "E2", "F2", "G2", "D3", "E3", "F3", "G3", "H2", "D4"];
    assert_eq!(
        inputs(&mut app, &cells),
        ["1", "2", "1", "2", "1", "2", "1", "2", "", ""]
    );
    assert_eq!(selected(&mut app), range("D2:G3"));
}

#[gpui_kit::test]
fn a_block_over_a_selection_that_is_not_a_multiple_pastes_once_and_selects_its_size(
    cx: &mut TestAppContext,
) {
    let mut app = Harness::open(
        cx,
        book_with(&[("A1", "1"), ("B1", "2"), ("A2", "3"), ("B2", "4")]),
    );
    app.select("A1:B2");
    app.dispatch(actions::Copy);
    app.select("D1:F3");
    app.dispatch(actions::Paste);
    let cells = ["D1", "E1", "F1", "D2", "E2", "F2", "D3", "E3", "F3"];
    assert_eq!(
        inputs(&mut app, &cells),
        ["1", "2", "", "3", "4", "", "", "", ""]
    );
    assert_eq!(selected(&mut app), range("D1:E2"));
}

#[gpui_kit::test]
fn one_undo_takes_back_a_whole_fill(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, book_with(&[("A1", "7")]));
    app.select("A1");
    app.dispatch(actions::Copy);
    app.select("C3:C5");
    app.dispatch(actions::Paste);
    assert_eq!(app.input("C5"), "7");
    app.undo();
    assert_eq!(
        inputs(&mut app, &["A1", "C3", "C4", "C5"]),
        ["7", "", "", ""]
    );
}

#[gpui_kit::test]
fn a_cut_pastes_once_over_a_bigger_selection(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, book_with(&[("A1", "7")]));
    app.select("A1");
    app.dispatch(actions::Cut);
    app.select("C3:C5");
    app.dispatch(actions::Paste);
    assert_eq!(
        inputs(&mut app, &["A1", "C3", "C4", "C5"]),
        ["", "7", "", ""]
    );
    assert_eq!(selected(&mut app), range("C3"));
}

#[gpui_kit::test]
fn the_copy_stays_ready_after_a_fill(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, book_with(&[("A1", "7")]));
    app.select("A1");
    app.dispatch(actions::Copy);
    app.select("C3:C4");
    app.dispatch(actions::Paste);
    app.select("E1:E2");
    app.dispatch(actions::Paste);
    assert_eq!(
        inputs(&mut app, &["C3", "C4", "E1", "E2"]),
        ["7", "7", "7", "7"]
    );
}

fn filtered_book_with_block() -> Workbook {
    let mut book = Workbook::new_empty().unwrap();
    let mut cells = vec![vec!["Id".to_string(), "City".to_string()]];
    for row in 1..=40u32 {
        cells.push(vec![row.to_string(), format!("City{:02}", row % 20)]);
    }
    book.set_inputs(SHEET, CellPos::default(), &cells).unwrap();
    book.toggle_auto_filter(SHEET, range("A1:B41")).unwrap();
    let shown = ShownValues {
        values: vec!["City00".to_string()],
        blanks: false,
    };
    book.set_column_filter(SHEET, ColIdx::clamped(1), Some(shown))
        .unwrap();
    book.set_input(SHEET, at("D1"), "a").unwrap();
    book.set_input(SHEET, at("E1"), "b").unwrap();
    book
}

#[gpui_kit::test]
fn a_tiled_paste_over_rows_a_filter_hides_is_refused(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, filtered_book_with_block());
    app.select("D1:E1");
    app.dispatch(actions::Copy);
    app.select("A21:D22");
    app.dispatch(actions::Paste);
    assert_eq!(
        inputs(&mut app, &["A21", "B21", "C21", "D21"]),
        ["20", "City00", "", ""]
    );
    assert!(
        app.notice_texts()
            .contains(&t!("filter.paste_refused").to_string())
    );
}

#[gpui_kit::test]
fn a_tiled_paste_over_visible_rows_of_a_filtered_sheet_fills_them(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, filtered_book_with_block());
    app.select("D1:E1");
    app.dispatch(actions::Copy);
    app.select("A21:D21");
    app.dispatch(actions::Paste);
    assert_eq!(
        inputs(&mut app, &["A21", "B21", "C21", "D21"]),
        ["a", "b", "a", "b"]
    );
}

fn two_rows_of_four_columns() -> Workbook {
    book_with(&[
        ("A1", "1"),
        ("B1", "2"),
        ("C1", "3"),
        ("D1", "4"),
        ("A2", "5"),
        ("B2", "6"),
        ("C2", "7"),
        ("D2", "8"),
    ])
}

#[gpui_kit::test]
fn a_whole_row_pasted_below_the_data_still_lands(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, two_rows_of_four_columns());
    app.select("A1:XFD1");
    app.dispatch(actions::Copy);
    app.select("A5:XFD5");
    app.dispatch(actions::Paste);
    assert_eq!(
        inputs(&mut app, &["A5", "B5", "C5", "D5", "E5"]),
        ["1", "2", "3", "4", ""]
    );
}

#[gpui_kit::test]
fn a_whole_row_pasted_over_another_whole_row_lands_once(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, two_rows_of_four_columns());
    app.select("A1:XFD1");
    app.dispatch(actions::Copy);
    app.select("A2:XFD2");
    app.dispatch(actions::Paste);
    assert_eq!(
        inputs(&mut app, &["A2", "B2", "C2", "D2", "E2"]),
        ["1", "2", "3", "4", ""]
    );
    app.undo();
    assert_eq!(
        inputs(&mut app, &["A2", "B2", "C2", "D2"]),
        ["5", "6", "7", "8"]
    );
}

#[gpui_kit::test]
fn a_whole_column_pasted_over_another_whole_column_lands_once(cx: &mut TestAppContext) {
    let mut app = Harness::open(
        cx,
        book_with(&[
            ("A1", "1"),
            ("A2", "2"),
            ("A3", "3"),
            ("A4", "4"),
            ("C1", "7"),
            ("C2", "8"),
            ("C3", "9"),
            ("C4", "10"),
        ]),
    );
    app.select("A1:A1048576");
    app.dispatch(actions::Copy);
    app.select("C1:C1048576");
    app.dispatch(actions::Paste);
    assert_eq!(
        inputs(&mut app, &["C1", "C2", "C3", "C4", "C5"]),
        ["1", "2", "3", "4", ""]
    );
}

#[gpui_kit::test]
fn one_cell_over_a_whole_column_still_lands_in_its_first_cell(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, book_with(&[("A1", "7")]));
    app.select("A1");
    app.dispatch(actions::Copy);
    app.select("C1:C1048576");
    app.dispatch(actions::Paste);
    assert_eq!(app.input("C1"), "7");
}

#[gpui_kit::test]
fn one_cell_over_a_selection_too_big_to_fill_pastes_once_without_an_error(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, book_with(&[("A1", "7")]));
    app.select("A1");
    app.dispatch(actions::Copy);
    app.select("D8:D1048576");
    app.dispatch(actions::Paste);
    assert_eq!(inputs(&mut app, &["D8", "D9"]), ["7", ""]);
    assert!(app.notice_texts().is_empty());
}

fn merged_d3_to_e3() -> Workbook {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("merged.xlsx");
    let mut source = rust_xlsxwriter::Workbook::new();
    let sheet = source.add_worksheet();
    sheet.write_number(0, 0, 7.0).unwrap();
    sheet
        .merge_range(2, 3, 2, 4, "merged", &rust_xlsxwriter::Format::new())
        .unwrap();
    source.save(&path).unwrap();
    zenkai_engine::open_xlsx(&path).unwrap().workbook
}

#[gpui_kit::test]
fn a_selection_that_reaches_a_merged_cell_takes_the_paste_as_it_always_did(
    cx: &mut TestAppContext,
) {
    let mut app = Harness::open(cx, merged_d3_to_e3());
    app.select("A1");
    app.dispatch(actions::Copy);
    app.select("C3:F3");
    app.dispatch(actions::Paste);
    assert_eq!(app.input("C3"), "7");
}

#[gpui_kit::test]
fn a_copy_that_left_out_hidden_rows_tiles_as_one_block(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, filtered_book_with_block());
    app.select("A1:B41");
    app.dispatch(actions::Copy);
    app.select("A50:B55");
    app.dispatch(actions::Paste);
    let cells = ["A50", "A51", "A52", "A53", "A54", "A55"];
    assert_eq!(
        inputs(&mut app, &cells),
        ["Id", "20", "40", "Id", "20", "40"]
    );
}

#[gpui_kit::test]
fn a_fill_right_that_would_pass_the_formula_limit_writes_nothing_and_says_so(
    cx: &mut TestAppContext,
) {
    // As long as Excel allows: the copy in C1 reads AA1, one character more.
    let longest = format!("=\"{}\"&Y1", "x".repeat(8_192 - 6));
    let mut app = Harness::open(cx, book_with(&[("A1", longest.as_str())]));
    let notices = app.notice_texts().len();
    app.select("A1:C1");
    app.dispatch(actions::FillRight);
    assert_eq!(
        inputs(&mut app, &["A1", "B1", "C1"]),
        [longest.as_str(), "", ""]
    );
    assert!(app.notice_texts().len() > notices);

    app.select("A1:B1");
    app.dispatch(actions::FillRight);
    assert_eq!(app.input("B1").len(), 8_192);
    app.undo();
    assert_eq!(inputs(&mut app, &["A1", "B1"]), [longest.as_str(), ""]);
}

#[gpui_kit::test]
fn a_paste_that_would_pass_the_formula_limit_writes_nothing_and_says_so(cx: &mut TestAppContext) {
    // As long as Excel allows: the copy in C1 reads AA1, one character more.
    let longest = format!("=\"{}\"&Y1", "x".repeat(8_192 - 6));
    let mut app = Harness::open(cx, book_with(&[("A1", longest.as_str())]));
    for target in ["C1", "B1:C1"] {
        let notices = app.notice_texts().len();
        app.select("A1");
        app.dispatch(actions::Copy);
        app.select(target);
        app.dispatch(actions::Paste);
        assert_eq!(
            inputs(&mut app, &["A1", "B1", "C1"]),
            [longest.as_str(), "", ""],
            "{target}"
        );
        assert!(app.notice_texts().len() > notices, "{target}");
    }

    app.select("A1");
    app.dispatch(actions::Copy);
    app.select("B1");
    app.dispatch(actions::Paste);
    assert_eq!(app.input("B1").len(), 8_192);
}

fn assert_text(app: &mut Harness<'_>, cell: &str, text: &str) {
    let pasted = app.update(|workspace, _| {
        let document = workspace.documents.active().expect("a workbook is open");
        let book = document.workbook().expect("the workbook is not busy");
        book.cell(document.sheet, at(cell))
    });
    assert_eq!(pasted.kind, ValueKind::Text, "{cell}");
    assert_eq!(pasted.text, text, "{cell}");
}

#[gpui_kit::test]
fn paste_values_of_a_text_pastes_the_text(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, book_with(&[("A1", "'00123"), ("A2", "'+5")]));
    app.select("A1:A2");
    app.dispatch(actions::Copy);
    app.select("C1");
    app.dispatch(actions::PasteValues);
    assert_text(&mut app, "C1", "00123");
    assert_text(&mut app, "C2", "+5");
}

// More visible rows than a paste gives formats to, with row 2 hidden by a filter.
fn many_filtered_rows() -> Workbook {
    const ROWS: u32 = 5_100;
    let mut book = Workbook::new_empty().unwrap();
    let mut cells = vec![vec!["City".to_string()]];
    for row in 1..=ROWS {
        let city = if row == 1 { "Rome" } else { "Oslo" };
        cells.push(vec![city.to_string()]);
    }
    book.set_inputs(SHEET, CellPos::default(), &cells).unwrap();
    // The rows a filter hides are left out of a paste inside its range only.
    let last = CellPos::new(RowIdx::clamped(ROWS.into()), at("F1").col);
    book.toggle_auto_filter(SHEET, Range::new(CellPos::default(), last))
        .unwrap();
    let shown = ShownValues {
        values: vec!["Oslo".to_string()],
        blanks: false,
    };
    book.set_column_filter(SHEET, ColIdx::default(), Some(shown))
        .unwrap();
    book.set_number_format(SHEET, range("E1"), "@").unwrap();
    book.set_input(SHEET, at("E1"), "00123").unwrap();
    book.set_number_format(SHEET, range("F4"), "@").unwrap();
    book
}

#[gpui_kit::test]
fn a_text_pasted_over_many_filtered_rows_stays_text(cx: &mut TestAppContext) {
    for paste in [PasteWay::Paste, PasteWay::Values] {
        let mut app = Harness::open(cx, many_filtered_rows());
        app.select("E1");
        app.dispatch(actions::Copy);
        app.select("F1:F5101");
        match paste {
            PasteWay::Paste => app.dispatch(actions::Paste),
            PasteWay::Values => app.dispatch(actions::PasteValues),
        }
        assert_eq!(app.input("F2"), "");
        for cell in ["F1", "F3", "F4", "F5101"] {
            assert_text(&mut app, cell, "00123");
        }
    }
}

#[derive(Clone, Copy)]
enum PasteWay {
    Paste,
    Values,
}

// A row with a blank, a quoted text, a number and a text from a formula.
fn mixed_row() -> Workbook {
    book_with(&[("B1", "'00123"), ("C1", "5"), ("D1", "=\"00\"&\"7\"")])
}

#[gpui_kit::test]
fn a_text_pasted_in_another_workbook_stays_text(cx: &mut TestAppContext) {
    for paste in [PasteWay::Paste, PasteWay::Values] {
        let mut app = Harness::open(cx, mixed_row());
        app.select("A1:D1");
        app.dispatch(actions::Copy);
        app.dispatch(actions::NewWorkbook);
        assert_eq!(app.input("B1"), "");
        app.select("A3");
        match paste {
            PasteWay::Paste => app.dispatch(actions::Paste),
            PasteWay::Values => app.dispatch(actions::PasteValues),
        }
        assert_eq!(app.input("A3"), "");
        assert_text(&mut app, "B3", "00123");
        assert_eq!(app.input("C3"), "5");
        assert_text(&mut app, "D3", "007");
    }
}

#[gpui_kit::test]
fn an_error_pasted_in_another_workbook_stays_an_error(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, book_with(&[("A1", "=1/0")]));
    app.select("A1");
    app.dispatch(actions::Copy);
    app.dispatch(actions::NewWorkbook);
    app.dispatch(actions::Paste);
    app.select("B1");
    app.commit_to_selection("=ISERROR(A1)");
    assert_eq!(
        app.with_workbook(|book, sheet| book.cell(sheet, at("B1")).text),
        "TRUE"
    );
}

#[gpui_kit::test]
fn a_paste_over_the_copied_cells_does_not_change_which_are_texts(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, book_with(&[("A1", "'00123"), ("B1", "5")]));
    app.select("A1:B1");
    app.dispatch(actions::Copy);
    app.select("B1");
    app.dispatch(actions::Paste);
    assert_text(&mut app, "B1", "00123");
    app.dispatch(actions::NewWorkbook);
    app.select("A3");
    app.dispatch(actions::Paste);
    assert_text(&mut app, "A3", "00123");
    app.select("C3");
    app.commit_to_selection("=ISNUMBER(B3)");
    assert_eq!(
        app.with_workbook(|book, sheet| book.cell(sheet, at("C3")).text),
        "TRUE"
    );
}

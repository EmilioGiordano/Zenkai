use gpui_kit::TestAppContext;
use zenkai_engine::{Engine, Workbook, open_xlsx};
use zenkai_i18n::t;
use zenkai_types::{CellPos, ColIdx, Range, RowIdx, SheetId, StyleChange};

use super::harness::Harness;
use crate::actions;

const SHEET: SheetId = SheetId(0);
const LARGE_ROWS: u32 = 20_000;

fn at(a1: &str) -> CellPos {
    CellPos::parse_a1(a1).unwrap()
}

fn range(a1: &str) -> Range {
    Range::parse_a1(a1).unwrap()
}

// Each column puts the rows in another order, so a test tells which one was the key.
fn records() -> Workbook {
    let mut book = Workbook::new_empty().unwrap();
    write_records(&mut book, SHEET);
    book
}

fn write_records(book: &mut Workbook, sheet: SheetId) {
    for (cell, text) in [
        ("A1", "c"),
        ("B1", "10"),
        ("C1", "x2"),
        ("A2", "a"),
        ("B2", "30"),
        ("C2", "x3"),
        ("A3", "b"),
        ("B3", "20"),
        ("C3", "x1"),
    ] {
        book.set_input(sheet, at(cell), text).unwrap();
    }
}

const AS_TYPED: [&str; 3] = ["c 10 x2", "a 30 x3", "b 20 x1"];
const BY_A: [&str; 3] = ["a 30 x3", "b 20 x1", "c 10 x2"];
const BY_B: [&str; 3] = ["c 10 x2", "b 20 x1", "a 30 x3"];
const BY_B_DOWN: [&str; 3] = ["a 30 x3", "b 20 x1", "c 10 x2"];
const BY_C: [&str; 3] = ["b 20 x1", "c 10 x2", "a 30 x3"];
const ONLY_B: [&str; 3] = ["c 10 x2", "a 20 x3", "b 30 x1"];

fn rows(app: &mut Harness<'_>) -> Vec<String> {
    let shown = app.with_workbook(|_, sheet| sheet);
    rows_of(app, shown)
}

fn rows_of(app: &mut Harness<'_>, sheet: SheetId) -> Vec<String> {
    app.with_workbook(|book, _| {
        (1..=3)
            .map(|row| ["A", "B", "C"].map(|column| at(&format!("{column}{row}"))))
            .map(|cells| cells.map(|cell| book.input(sheet, cell)).join(" "))
            .collect()
    })
}

fn selected(app: &mut Harness<'_>) -> Range {
    app.update(|workspace, cx| workspace.grid.read(cx).selection().range())
}

fn active(app: &mut Harness<'_>) -> CellPos {
    app.update(|workspace, cx| workspace.grid.read(cx).selection().active)
}

fn undo_depth(app: &mut Harness<'_>) -> usize {
    app.with_workbook(|workbook, _| workbook.undo_depth())
}

fn asks(app: &mut Harness<'_>) -> bool {
    let question = (
        t!("sort.warning.title").to_string(),
        t!("sort.warning.detail").to_string(),
    );
    match app.question() {
        Some(shown) => {
            assert_eq!(shown, question);
            true
        }
        None => false,
    }
}

// Past the question, which keeps the commands of the user out while it is open.
fn write_behind(app: &mut Harness<'_>, a1: &'static str) {
    app.update_in(|workspace, window, cx| {
        let id = workspace.documents.active_id().unwrap();
        workspace.edit_document(id, window, cx, move |book| {
            book.set_input(SHEET, at(a1), "written")
        })
    });
}

fn expanded(cx: &mut TestAppContext, selection: &str, sorted: [&str; 3]) {
    let mut app = Harness::open(cx, records());
    app.select(selection);
    let depth = undo_depth(&mut app);
    let cursor = active(&mut app);
    app.dispatch(actions::SortAscending);
    assert!(asks(&mut app), "{selection}");
    assert_eq!(rows(&mut app), AS_TYPED);
    app.answer_prompt(t!("sort.warning.expand"));
    assert_eq!(rows(&mut app), sorted);
    assert_eq!(selected(&mut app), range(selection));
    assert_eq!(active(&mut app), cursor);
    assert_eq!(undo_depth(&mut app), depth + 1);
    app.undo();
    assert_eq!(rows(&mut app), AS_TYPED);
    assert_eq!(undo_depth(&mut app), depth);
}

#[gpui_kit::test]
fn expanding_to_both_sides_keeps_the_rows_whole_and_one_undo_brings_them_back(
    cx: &mut TestAppContext,
) {
    expanded(cx, "B1:B3", BY_B);
}

#[gpui_kit::test]
fn expanding_to_the_right_takes_every_column_up_to_a_blank_one(cx: &mut TestAppContext) {
    expanded(cx, "A1:A3", BY_A);
}

#[gpui_kit::test]
fn expanding_to_the_left_takes_every_column_up_to_the_edge(cx: &mut TestAppContext) {
    expanded(cx, "C1:C3", BY_C);
}

#[gpui_kit::test]
fn expanding_takes_the_rows_of_the_block_that_were_not_selected(cx: &mut TestAppContext) {
    expanded(cx, "B2:B3", BY_B);
    expanded(cx, "B1:C1", BY_B);
}

#[gpui_kit::test]
fn a_selection_of_two_columns_sorts_alone_without_a_question(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, records());
    app.select("A1:B3");
    app.dispatch(actions::SortAscending);
    assert!(!asks(&mut app));
    assert_eq!(rows(&mut app), ["a 30 x2", "b 20 x3", "c 10 x1"]);
}

// A selection that moved to column A would sort by A the second time.
#[gpui_kit::test]
fn a_second_sort_after_expanding_asks_again_and_keeps_its_key(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, records());
    app.select("B1:B3");
    app.dispatch(actions::SortAscending);
    app.answer_prompt(t!("sort.warning.expand"));
    assert_eq!(rows(&mut app), BY_B);
    app.dispatch(actions::SortDescending);
    assert!(asks(&mut app));
    app.answer_prompt(t!("sort.warning.expand"));
    assert_eq!(rows(&mut app), BY_B_DOWN);
}

#[gpui_kit::test]
fn expanding_stops_before_a_blank_column(cx: &mut TestAppContext) {
    let mut book = records();
    for (cell, text) in [("E1", "e1"), ("E2", "e2"), ("E3", "e3")] {
        book.set_input(SHEET, at(cell), text).unwrap();
    }
    let mut app = Harness::open(cx, book);
    app.select("B1:B3");
    app.dispatch(actions::SortAscending);
    app.answer_prompt(t!("sort.warning.expand"));
    assert_eq!(rows(&mut app), BY_B);
    assert_eq!(
        ["E1", "E2", "E3"].map(|cell| app.input(cell)),
        ["e1", "e2", "e3"]
    );
}

#[gpui_kit::test]
fn continuing_sorts_only_the_selection(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, records());
    app.select("B1:B3");
    app.dispatch(actions::SortAscending);
    assert!(asks(&mut app));
    app.answer_prompt(t!("sort.warning.continue"));
    assert_eq!(rows(&mut app), ONLY_B);
    assert_eq!(selected(&mut app), range("B1:B3"));
    app.undo();
    assert_eq!(rows(&mut app), AS_TYPED);
}

#[gpui_kit::test]
fn cancelling_changes_nothing_and_says_nothing(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, records());
    app.select("B1:B3");
    let depth = undo_depth(&mut app);
    app.dispatch(actions::SortAscending);
    app.answer_prompt(t!("button.cancel"));
    assert_eq!(rows(&mut app), AS_TYPED);
    assert_eq!(selected(&mut app), range("B1:B3"));
    assert_eq!(undo_depth(&mut app), depth);
    assert!(app.notice_texts().is_empty());
    assert!(!asks(&mut app));
}

#[gpui_kit::test]
fn a_selection_of_the_whole_table_sorts_at_once(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, records());
    app.select("A1:C3");
    app.dispatch(actions::SortAscending);
    assert!(!asks(&mut app));
    assert_eq!(rows(&mut app), BY_A);
}

#[gpui_kit::test]
fn one_cell_sorts_its_region_without_a_question(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, records());
    app.select("B2");
    app.dispatch(actions::SortAscending);
    assert!(!asks(&mut app));
    assert_eq!(rows(&mut app), BY_B);
}

#[gpui_kit::test]
fn the_titles_of_the_block_stay_above_it(cx: &mut TestAppContext) {
    let mut book = Workbook::new_empty().unwrap();
    for (cell, text) in [
        ("A1", "Name"),
        ("B1", "Total"),
        ("A2", "c"),
        ("B2", "3"),
        ("A3", "a"),
        ("B3", "1"),
        ("A4", "b"),
        ("B4", "2"),
    ] {
        book.set_input(SHEET, at(cell), text).unwrap();
    }
    let mut app = Harness::open(cx, book);
    app.select("B3:B4");
    app.dispatch(actions::SortAscending);
    app.answer_prompt(t!("sort.warning.expand"));
    assert_eq!(
        ["A1", "A2", "A3", "A4"].map(|cell| app.input(cell)),
        ["Name", "a", "b", "c"]
    );
}

#[gpui_kit::test]
fn data_that_touches_the_selection_by_a_corner_asks(cx: &mut TestAppContext) {
    let mut book = Workbook::new_empty().unwrap();
    for (cell, text) in [("A4", "x"), ("B1", "3"), ("B2", "1"), ("B3", "2")] {
        book.set_input(SHEET, at(cell), text).unwrap();
    }
    let mut app = Harness::open(cx, book);
    app.select("B1:B3");
    app.dispatch(actions::SortAscending);
    assert!(asks(&mut app));
}

fn sorted_alone(cx: &mut TestAppContext, beside: &[(&str, &str)], styled: Option<&str>) {
    let mut book = Workbook::new_empty().unwrap();
    for (cell, text) in [("B2", "3"), ("B3", "1"), ("B4", "2")] {
        book.set_input(SHEET, at(cell), text).unwrap();
    }
    for (cell, text) in beside {
        book.set_input(SHEET, at(cell), text).unwrap();
    }
    if let Some(cells) = styled {
        book.apply_style(SHEET, range(cells), StyleChange::Bold(true))
            .unwrap();
    }
    let mut app = Harness::open(cx, book);
    app.select("B2:B4");
    app.dispatch(actions::SortAscending);
    assert!(!asks(&mut app), "{beside:?}");
    assert_eq!(
        ["B2", "B3", "B4"].map(|cell| app.input(cell)),
        ["1", "2", "3"]
    );
}

#[gpui_kit::test]
fn data_past_a_blank_row_does_not_ask(cx: &mut TestAppContext) {
    sorted_alone(cx, &[("B6", "9"), ("C6", "x")], None);
}

#[gpui_kit::test]
fn data_past_a_blank_column_does_not_ask(cx: &mut TestAppContext) {
    sorted_alone(cx, &[("D2", "x"), ("D3", "x"), ("D4", "x")], None);
}

#[gpui_kit::test]
fn a_blank_cell_with_a_format_beside_does_not_ask(cx: &mut TestAppContext) {
    sorted_alone(cx, &[], Some("A2:C4"));
}

#[gpui_kit::test]
fn a_formula_beside_that_shows_nothing_asks(cx: &mut TestAppContext) {
    // The second one is beside the selection only where it spills.
    for (cell, formula) in [("C2", "=\"\""), ("C1", "=G1:G2&\"\"")] {
        let mut book = Workbook::new_empty().unwrap();
        for (cell, text) in [("B2", "2"), ("B3", "1"), (cell, formula)] {
            book.set_input(SHEET, at(cell), text).unwrap();
        }
        let mut app = Harness::open(cx, book);
        app.select("B2:B3");
        app.dispatch(actions::SortAscending);
        assert!(asks(&mut app), "{formula}");
    }
}

#[gpui_kit::test]
fn a_row_asks_and_alone_it_has_nothing_to_sort(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, records());
    app.select("A1:B1");
    app.dispatch(actions::SortAscending);
    assert!(asks(&mut app));
    app.answer_prompt(t!("sort.warning.continue"));
    let refused = t!("notice.nothing_to_sort").to_string();
    assert!(app.notice_texts().contains(&refused));
    assert_eq!(rows(&mut app), AS_TYPED);
}

#[gpui_kit::test]
fn a_whole_column_expands_to_the_block_it_crosses(cx: &mut TestAppContext) {
    expanded(cx, "A1:A1048576", BY_A);
}

fn with_merged_cells_beside() -> Workbook {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("merged.xlsx");
    let mut source = rust_xlsxwriter::Workbook::new();
    let sheet = source.add_worksheet();
    for (row, text) in [(0, "c"), (1, "a"), (2, "b")] {
        sheet.write_string(row, 0, text).unwrap();
    }
    sheet
        .merge_range(0, 1, 1, 1, "merged", &rust_xlsxwriter::Format::new())
        .unwrap();
    source.save(&path).unwrap();
    open_xlsx(&path).unwrap().workbook
}

#[gpui_kit::test]
fn expanding_over_merged_cells_is_refused_and_changes_nothing(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, with_merged_cells_beside());
    app.select("A1:A3");
    let (before, depth) = (rows(&mut app), undo_depth(&mut app));
    app.dispatch(actions::SortAscending);
    assert!(asks(&mut app));
    app.answer_prompt(t!("sort.warning.expand"));
    let refused = t!("notice.merged_cells").to_string();
    assert!(app.notice_texts().contains(&refused));
    assert_eq!(rows(&mut app), before);
    assert_eq!(undo_depth(&mut app), depth);
    assert_eq!(selected(&mut app), range("A1:A3"));
}

#[gpui_kit::test]
fn a_hidden_column_beside_moves_with_its_rows(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, records());
    app.select("C1:C1048576");
    app.dispatch(actions::HideColumns);
    app.select("A1:A3");
    app.dispatch(actions::SortAscending);
    assert!(asks(&mut app));
    app.answer_prompt(t!("sort.warning.expand"));
    assert_eq!(rows(&mut app), BY_A);
}

#[gpui_kit::test]
fn several_areas_are_refused_without_a_question(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, records());
    app.select_areas(&["A1:A3", "C1:C3"]);
    app.dispatch(actions::SortAscending);
    assert!(!asks(&mut app));
    let refused = t!("notice.multiple_selections").to_string();
    assert!(app.notice_texts().contains(&refused));
    assert_eq!(rows(&mut app), AS_TYPED);
}

#[gpui_kit::test]
fn the_sort_of_a_filter_list_does_not_ask(cx: &mut TestAppContext) {
    let mut book = Workbook::new_empty().unwrap();
    for (cell, text) in [
        ("A1", "Name"),
        ("B1", "Total"),
        ("A2", "c"),
        ("B2", "3"),
        ("A3", "a"),
        ("B3", "1"),
    ] {
        book.set_input(SHEET, at(cell), text).unwrap();
    }
    let mut app = Harness::open(cx, book);
    app.select("A1");
    app.dispatch(actions::ToggleAutoFilter);
    app.select("B1:B3");
    app.press("alt-down");
    // Back from the search box to the menu's first item, Sort Smallest to Largest.
    app.press("shift-tab");
    app.press("enter");
    assert!(!asks(&mut app));
    assert_eq!(["A2", "A3"].map(|cell| app.input(cell)), ["a", "c"]);
}

fn stale_answer(cx: &mut TestAppContext, answer: &str, change: impl FnOnce(&mut Harness<'_>)) {
    let mut app = Harness::open(cx, records());
    app.select("B1:B3");
    app.dispatch(actions::SortAscending);
    change(&mut app);
    app.answer_prompt(answer);
    assert_eq!(rows(&mut app), AS_TYPED);
    let refused = t!("sort.warning.stale").to_string();
    assert!(app.notice_texts().contains(&refused), "{answer}");
}

#[gpui_kit::test]
fn nothing_is_sorted_when_the_workbook_changed_during_the_question(cx: &mut TestAppContext) {
    for answer in [t!("sort.warning.expand"), t!("sort.warning.continue")] {
        stale_answer(cx, answer, |app| write_behind(app, "D9"));
    }
}

#[gpui_kit::test]
fn nothing_is_sorted_when_the_selection_moved_during_the_question(cx: &mut TestAppContext) {
    for answer in [t!("sort.warning.expand"), t!("sort.warning.continue")] {
        stale_answer(cx, answer, |app| app.select("C1:C3"));
    }
}

#[gpui_kit::test]
fn nothing_is_sorted_when_another_sheet_is_shown_during_the_question(cx: &mut TestAppContext) {
    const OTHER: SheetId = SheetId(1);
    let mut book = records();
    book.add_sheet().unwrap();
    write_records(&mut book, OTHER);
    let mut app = Harness::open(cx, book);
    app.select("B1:B3");
    app.dispatch(actions::SortAscending);
    assert!(app.update_in_window(|workspace, window, cx| workspace.show_sheet(OTHER, window, cx)));
    app.select("B1:B3");
    app.answer_prompt(t!("sort.warning.expand"));
    for sheet in [SHEET, OTHER] {
        assert_eq!(rows_of(&mut app, sheet), AS_TYPED);
    }
    let refused = t!("sort.warning.stale").to_string();
    assert!(app.notice_texts().contains(&refused));
}

fn large_records() -> Workbook {
    let mut book = Workbook::new_empty().unwrap();
    let lines: Vec<Vec<String>> = (1..=LARGE_ROWS)
        .rev()
        .map(|number| vec![number.to_string(), format!("r{number}")])
        .collect();
    book.set_inputs(SHEET, CellPos::default(), &lines).unwrap();
    // Widens the used area past what is read on the spot.
    book.set_input(SHEET, at("H1"), "x").unwrap();
    book
}

#[gpui_kit::test]
fn a_large_sheet_is_read_in_the_background_before_the_question(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, large_records());
    app.select(&format!("A1:A{LARGE_ROWS}"));
    app.dispatch_unsettled(actions::SortAscending);
    assert!(!asks(&mut app));
    app.settle();
    assert!(asks(&mut app));
    app.answer_prompt(t!("sort.warning.expand"));
    for row in [1, 2, LARGE_ROWS] {
        assert_eq!(app.input(&format!("A{row}")), row.to_string());
        assert_eq!(app.input(&format!("B{row}")), format!("r{row}"));
    }
}

#[gpui_kit::test]
fn an_edit_before_a_large_sheet_is_read_drops_the_sort_without_a_question(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, large_records());
    app.select(&format!("A1:A{LARGE_ROWS}"));
    app.dispatch_unsettled(actions::SortAscending);
    write_behind(&mut app, "J1");
    app.settle();
    assert!(!asks(&mut app));
    assert_eq!(app.input("A1"), LARGE_ROWS.to_string());
    let refused = t!("region.stale").to_string();
    assert!(app.notice_texts().contains(&refused));
}

#[gpui_kit::test]
fn a_sort_given_while_an_edit_runs_never_leaves_the_data_beside_behind(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, records());
    app.select("B1:B3");
    write_behind(&mut app, "E9");
    app.dispatch_unsettled(actions::SortAscending);
    app.settle();
    assert!(!asks(&mut app));
    assert_eq!(rows(&mut app), AS_TYPED);
    let refused = t!("sort.warning.still_calculating").to_string();
    assert!(app.notice_texts().contains(&refused));
}

#[gpui_kit::test]
fn a_sort_given_while_an_edit_runs_follows_it_with_nothing_beside(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, records());
    app.select("A1:C3");
    write_behind(&mut app, "E9");
    app.dispatch_unsettled(actions::SortAscending);
    app.settle();
    assert_eq!(rows(&mut app), BY_A);
    assert_eq!(app.input("E9"), "written");
}

#[gpui_kit::test]
fn a_row_given_while_an_edit_runs_says_that_there_is_nothing_to_sort(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, records());
    app.select("E5:F5");
    write_behind(&mut app, "H9");
    app.dispatch_unsettled(actions::SortAscending);
    app.settle();
    let refused = t!("notice.nothing_to_sort").to_string();
    assert!(app.notice_texts().contains(&refused));
}

// A diagonal of cells costs the scan a whole edge for each step.
fn scattered() -> Workbook {
    let mut book = Workbook::new_empty().unwrap();
    for step in 0..400_u16 {
        let cell = CellPos::new(
            RowIdx::clamped(i64::from(step)),
            ColIdx::clamped(i64::from(step)),
        );
        book.set_input(SHEET, cell, &step.to_string()).unwrap();
    }
    book.set_input(SHEET, at("A2"), "-1").unwrap();
    book
}

#[gpui_kit::test]
fn data_too_scattered_to_expand_to_still_lets_the_column_be_sorted(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, scattered());
    app.select("A1:A2");
    app.dispatch(actions::SortAscending);
    let question = (
        t!("sort.warning.title").to_string(),
        t!("sort.warning.scattered").to_string(),
    );
    assert_eq!(app.question(), Some(question));
    assert_eq!(["A1", "A2"].map(|cell| app.input(cell)), ["0", "-1"]);
    app.answer_prompt(t!("sort.warning.continue"));
    assert_eq!(
        ["A1", "A2", "B2"].map(|cell| app.input(cell)),
        ["-1", "0", "1"]
    );
}

#[gpui_kit::test]
fn a_read_only_workbook_refuses_without_a_question(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, records());
    app.update(|workspace, _| workspace.documents.active_mut().unwrap().read_only = true);
    app.select("B1:B3");
    app.dispatch(actions::SortAscending);
    assert!(!asks(&mut app));
    let refused = t!("notice.read_only_refused").to_string();
    assert!(app.notice_texts().contains(&refused));
    assert_eq!(rows(&mut app), AS_TYPED);
}

#[gpui_kit::test]
fn expanding_leaves_a_hidden_row_in_its_place(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, records());
    app.select("A2:XFD2");
    app.dispatch(actions::HideRows);
    app.select("A1:A3");
    app.dispatch(actions::SortAscending);
    assert!(asks(&mut app));
    app.answer_prompt(t!("sort.warning.expand"));
    assert_eq!(rows(&mut app), ["b 20 x1", "a 30 x3", "c 10 x2"]);
}

#[gpui_kit::test]
fn a_second_sort_during_the_question_does_nothing(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, records());
    app.select("B1:B3");
    let depth = undo_depth(&mut app);
    app.dispatch(actions::SortAscending);
    app.dispatch(actions::SortDescending);
    assert!(asks(&mut app));
    app.answer_prompt(t!("sort.warning.expand"));
    assert!(!asks(&mut app));
    assert_eq!(rows(&mut app), BY_B);
    assert_eq!(undo_depth(&mut app), depth + 1);
}

// Excel does the same: every row stays whole, and the blank ones go last.
#[gpui_kit::test]
fn a_whole_column_over_two_blocks_sorts_them_as_one(cx: &mut TestAppContext) {
    let mut book = Workbook::new_empty().unwrap();
    for (cell, text) in [
        ("A1", "Name"),
        ("B1", "Total"),
        ("A2", "c"),
        ("B2", "3"),
        ("A3", "a"),
        ("B3", "1"),
        ("A5", "City"),
        ("B5", "Sum"),
        ("A6", "z"),
        ("B6", "9"),
        ("A7", "y"),
        ("B7", "0"),
    ] {
        book.set_input(SHEET, at(cell), text).unwrap();
    }
    let mut app = Harness::open(cx, book);
    app.select("B1:B1048576");
    app.dispatch(actions::SortAscending);
    app.answer_prompt(t!("sort.warning.expand"));
    let sorted = (1..=7)
        .map(|row| {
            let [name, total] = ["A", "B"].map(|column| app.input(&format!("{column}{row}")));
            format!("{name} {total}")
        })
        .collect::<Vec<_>>();
    assert_eq!(
        sorted,
        ["Name Total", "y 0", "a 1", "c 3", "z 9", "City Sum", " "]
    );
}

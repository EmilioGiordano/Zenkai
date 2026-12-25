use gpui_kit::{Focusable, TestAppContext, px};
use zenkai_engine::{Engine, Workbook};
use zenkai_i18n::t;
use zenkai_types::{CellPos, ColIdx, Range, RowIdx, SheetId};

use super::harness::{Harness, window_area};
use crate::actions;

const SHEET: SheetId = SheetId(0);

fn column(values: &[&str]) -> Workbook {
    let mut book = Workbook::new_empty().unwrap();
    let rows: Vec<Vec<String>> = values.iter().map(|value| vec![value.to_string()]).collect();
    book.set_inputs(SHEET, CellPos::default(), &rows).unwrap();
    book
}

fn highlighted(app: &mut Harness<'_>, a1: &str) -> bool {
    app.with_workbook(|workbook, sheet| {
        let pos = CellPos::parse_a1(a1).unwrap();
        workbook.shown_style(sheet, pos).unwrap().fill.is_some()
    })
}

#[gpui_kit::test]
fn text_to_columns_finish_splits_the_cells_and_one_undo_takes_them_back(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, column(&["a;b", "c;d"]));
    app.select("A1:A2");
    app.dispatch(actions::TextToColumns);
    app.dispatch(actions::TextToColumnsSemicolon);
    app.dispatch(actions::TextToColumnsFinish);
    assert_eq!(app.input("A1"), "a");
    assert_eq!(app.input("B1"), "b");
    assert_eq!(app.input("A2"), "c");
    assert_eq!(app.input("B2"), "d");
    app.undo();
    assert_eq!(app.input("A1"), "a;b");
    assert_eq!(app.input("A2"), "c;d");
    assert_eq!(app.input("B1"), "");
    assert_eq!(app.input("B2"), "");
}

#[gpui_kit::test]
fn fill_series_fills_the_selection_and_one_undo_empties_it_again(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, column(&["1", "", "", ""]));
    app.select("A1:A4");
    app.dispatch(actions::FillSeries);
    app.dispatch(actions::ApplyFillSeries);
    assert_eq!(app.input("A2"), "2");
    assert_eq!(app.input("A4"), "4");
    app.undo();
    assert_eq!(app.input("A1"), "1");
    assert_eq!(app.input("A2"), "");
    assert_eq!(app.input("A4"), "");
}

#[gpui_kit::test]
fn a_greater_than_rule_highlights_only_the_cells_above_the_value(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, column(&["1", "5", "20"]));
    app.select("A1:A3");
    app.dispatch(actions::CondGreaterThan);
    app.type_text("10");
    app.dispatch(actions::ApplyCondFmt);
    assert!(highlighted(&mut app, "A3"));
    assert!(!highlighted(&mut app, "A2"));
    assert!(!highlighted(&mut app, "A1"));
    app.undo();
    assert!(!highlighted(&mut app, "A3"));
}

#[gpui_kit::test]
fn the_fill_down_shortcut_copies_the_top_cell_and_one_undo_takes_the_copies_back(
    cx: &mut TestAppContext,
) {
    let mut app = Harness::open(cx, column(&["7", "", ""]));
    app.select("A1:A3");
    app.press("ctrl-d");
    assert_eq!(app.input("A2"), "7");
    assert_eq!(app.input("A3"), "7");
    app.undo();
    assert_eq!(app.input("A2"), "");
    assert_eq!(app.input("A3"), "");
}

#[gpui_kit::test]
fn a_harness_workspace_never_writes_the_session_or_the_recent_files(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, column(&["1"]));
    app.update(|workspace, cx| {
        workspace.persist_session(cx);
        workspace.remember_recent(std::path::Path::new("book.xlsx"), cx);
    });
    app.settle();
    let (session_queued, session_writing, recent_writes) = app.update(|workspace, _| {
        (
            workspace.unwritten_session.is_some(),
            workspace.session_writing,
            workspace
                .recent_saves
                .load(std::sync::atomic::Ordering::SeqCst),
        )
    });
    assert!(!session_queued && !session_writing);
    assert_eq!(recent_writes, 0);
}

#[gpui_kit::test]
fn text_to_columns_opens_its_wizard_on_a_selection_that_starts_below_a1(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, column(&["7", "ana,10", "bea,20"]));
    app.select("A2:A3");
    app.dispatch(actions::TextToColumns);
    assert!(app.update(|workspace, _| workspace.text_columns_open()));
}

fn assert_drawn_inside_the_window(app: &mut Harness<'_>, selector: &'static str) {
    let panel = app
        .drawn_bounds(selector)
        .unwrap_or_else(|| panic!("{selector} is not drawn"));
    assert!(panel.size.width > px(0.0) && panel.size.height > px(0.0));
    assert!(
        panel.is_contained_within(&window_area()),
        "{selector} is at {panel:?}, outside the window {:?}",
        window_area()
    );
}

#[gpui_kit::test]
fn the_text_to_columns_wizard_is_drawn_inside_the_window(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, column(&["7", "ana,10", "bea,20"]));
    app.select("A2:A3");
    app.dispatch(actions::TextToColumns);
    assert_drawn_inside_the_window(&mut app, "text-columns-dialog");
}

#[gpui_kit::test]
fn fill_series_opens_after_a_text_to_columns_wizard_is_closed(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, column(&["7", "ana,10", "bea,20"]));
    app.select("A2:A3");
    app.dispatch(actions::TextToColumns);
    app.dispatch(actions::CloseTextToColumns);
    assert!(!app.update(|workspace, _| workspace.text_columns_open()));
    app.dispatch(actions::FillSeries);
    assert!(app.update(|workspace, _| workspace.fill_series_is_open()));
}

#[gpui_kit::test]
fn a_refused_text_to_columns_leaves_no_session_and_fill_series_still_opens(
    cx: &mut TestAppContext,
) {
    let mut app = Harness::open(cx, column(&["7", "ana,10", "bea,20"]));
    app.select("C1:C3");
    app.dispatch(actions::TextToColumns);
    assert!(!app.update(|workspace, _| workspace.text_columns_open()));
    app.select("A1:A3");
    app.dispatch(actions::FillSeries);
    assert!(app.update(|workspace, _| workspace.fill_series_is_open()));
}

#[gpui_kit::test]
fn the_text_to_columns_advanced_dialog_is_drawn_inside_the_window(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, column(&["a;b", "c;d"]));
    app.select("A1:A2");
    app.dispatch(actions::TextToColumns);
    app.dispatch(actions::TextToColumnsAdvanced);
    assert_drawn_inside_the_window(&mut app, "text-columns-advanced");
}

#[gpui_kit::test]
fn the_text_to_columns_replace_confirmation_is_drawn_inside_the_window(cx: &mut TestAppContext) {
    let mut book = column(&["a;b", "c;d"]);
    book.set_inputs(
        SHEET,
        CellPos::parse_a1("B1").unwrap(),
        &[vec!["kept".to_string()]],
    )
    .unwrap();
    let mut app = Harness::open(cx, book);
    app.select("A1:A2");
    app.dispatch(actions::TextToColumns);
    app.dispatch(actions::TextToColumnsSemicolon);
    app.dispatch(actions::TextToColumnsFinish);
    assert_drawn_inside_the_window(&mut app, "text-columns-confirm");
    assert_eq!(app.input("B1"), "kept");
}

// A text header over names, amounts and dates, each date with a format of its own.
fn people() -> Workbook {
    let mut book = Workbook::new_empty().unwrap();
    let rows: Vec<Vec<String>> = [
        ["Name", "Amount", "When"],
        ["Carol", "30", "45361"],
        ["Alice", "10", "45296"],
        ["Bob", "20", "45342"],
    ]
    .iter()
    .map(|row| row.iter().map(ToString::to_string).collect())
    .collect();
    book.set_inputs(SHEET, CellPos::default(), &rows).unwrap();
    for (a1, format) in [
        ("C2", "yyyy-mm-dd"),
        ("C3", "dd/mm/yyyy"),
        ("C4", "m/d/yyyy"),
    ] {
        let at = CellPos::parse_a1(a1).unwrap();
        book.set_number_format(SHEET, Range::single(at), format)
            .unwrap();
    }
    book
}

// A row of the table: its name, its amount and its date with the format it shows in.
type Line = (String, String, Option<f64>, String);

fn table(app: &mut Harness<'_>) -> Vec<Line> {
    app.with_workbook(|workbook, sheet| {
        (1..=4)
            .map(|row| {
                let at = |col: &str| CellPos::parse_a1(&format!("{col}{row}")).unwrap();
                let date = workbook.cell(sheet, at("C"));
                (
                    workbook.input(sheet, at("A")),
                    workbook.input(sheet, at("B")),
                    date.number,
                    date.style.num_fmt,
                )
            })
            .collect()
    })
}

fn row(name: &str, amount: &str, date: Option<f64>, format: &str) -> Line {
    (
        name.to_string(),
        amount.to_string(),
        date,
        format.to_string(),
    )
}

fn sorted_people() -> Vec<Line> {
    vec![
        row("Name", "Amount", None, "general"),
        row("Alice", "10", Some(45296.0), "dd/mm/yyyy"),
        row("Bob", "20", Some(45342.0), "m/d/yyyy"),
        row("Carol", "30", Some(45361.0), "yyyy-mm-dd"),
    ]
}

#[gpui_kit::test]
fn sort_a_to_z_from_one_cell_keeps_the_header_and_moves_each_date_format(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, people());
    let before = table(&mut app);
    app.select("A2");
    app.dispatch(actions::SortAscending);
    assert_eq!(table(&mut app), sorted_people());
    app.undo();
    assert_eq!(table(&mut app), before);
}

#[gpui_kit::test]
fn the_filter_dropdown_sort_keeps_the_header_and_moves_each_date_format(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, people());
    app.select("A1");
    app.dispatch(actions::ToggleAutoFilter);
    let before = table(&mut app);
    app.select("B1");
    app.press("alt-down");
    // Back from the search box to the menu's first item, Sort Smallest to Largest.
    app.press("shift-tab");
    app.press("enter");
    assert_eq!(table(&mut app), sorted_people());
    app.undo();
    assert_eq!(table(&mut app), before);
}

// The sales sheet of issue 459: each column holds another type, and column A runs past the
// million rows after which the region scan used to stop at the first column.
fn sales_table(rows: usize) -> Workbook {
    let mut book = Workbook::new_empty().unwrap();
    let ids: Vec<Vec<String>> = std::iter::once("ID".to_string())
        .chain((1..rows).map(|id| id.to_string()))
        .map(|value| vec![value])
        .collect();
    book.set_inputs(SHEET, CellPos::default(), &ids).unwrap();
    let others = [
        [
            "Fecha", "Cliente", "Región", "Producto", "Cantidad", "Precio", "Total",
        ],
        ["2024-01-05", "Acme", "Norte", "Tornillo", "3", "2.5", "7.5"],
        ["2024-02-11", "Globex", "Sur", "Tuerca", "10", "0.75", "7.5"],
    ];
    let others: Vec<Vec<String>> = others
        .iter()
        .map(|row| row.iter().map(ToString::to_string).collect())
        .collect();
    let origin = CellPos::parse_a1("B1").unwrap();
    book.set_inputs(SHEET, origin, &others).unwrap();
    book
}

fn filter_range(app: &mut Harness<'_>) -> Option<Range> {
    app.with_workbook(|workbook, sheet| workbook.auto_filter(sheet).map(|view| view.range))
}

fn columns_with_a_filter_button(app: &mut Harness<'_>, table: Range) -> Vec<bool> {
    app.update(|workspace, cx| {
        let grid = workspace.grid.read(cx);
        let bar = grid.filter().expect("the grid shows the filter bar");
        (table.start.col.get()..=table.end.col.get())
            .map(|col| bar.has_button(ColIdx::clamped(i64::from(col))))
            .collect()
    })
}

fn filters_the_whole_table_from_each_start(app: &mut Harness<'_>, whole: &str, starts: &[&str]) {
    let table = Range::parse_a1(whole).unwrap();
    for start in starts {
        app.select(start);
        app.dispatch(actions::ToggleAutoFilter);
        assert_eq!(filter_range(app), Some(table), "filter from {start}");
        assert!(
            columns_with_a_filter_button(app, table)
                .iter()
                .all(|shown| *shown),
            "every header has an arrow when filtering from {start}"
        );
        app.dispatch(actions::ToggleAutoFilter);
        assert_eq!(filter_range(app), None);
    }
}

#[gpui_kit::test]
fn the_filter_covers_every_column_of_a_mixed_table_from_any_cell(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, sales_table(50));
    filters_the_whole_table_from_each_start(&mut app, "A1:H50", &["A1", "D1", "H1", "C3"]);
}

#[gpui_kit::test]
fn the_filter_covers_every_column_of_a_table_past_a_million_rows(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, sales_table(1_000_001));
    filters_the_whole_table_from_each_start(&mut app, "A1:H1000001", &["A1", "D1"]);
}

pub(super) fn notice_texts(app: &mut Harness<'_>) -> Vec<String> {
    app.update(|workspace, _| {
        workspace
            .notices
            .newest_first()
            .map(|notice| notice.text.to_string())
            .collect()
    })
}

pub(super) fn staircase(steps: u32) -> Workbook {
    let mut book = Workbook::new_empty().unwrap();
    for step in 0..steps {
        let pos = CellPos::new(
            zenkai_types::RowIdx::clamped(i64::from(step)),
            ColIdx::clamped(i64::from(step)),
        );
        book.set_input(SHEET, pos, "1").unwrap();
    }
    book
}

#[gpui_kit::test]
fn a_filter_whose_region_scan_is_over_budget_is_refused_with_a_notice(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, staircase(300));
    app.select("A1");
    app.dispatch(actions::ToggleAutoFilter);
    assert_eq!(filter_range(&mut app), None);
    assert!(notice_texts(&mut app).contains(&t!("filter.region_too_large").to_string()));
}

#[gpui_kit::test]
fn a_lone_filled_cell_is_filtered_as_its_own_region(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, column(&["x"]));
    app.select("A1");
    app.dispatch(actions::ToggleAutoFilter);
    assert_eq!(filter_range(&mut app), Range::parse_a1("A1"));
}

#[gpui_kit::test]
fn a_lone_empty_cell_has_nothing_to_filter_and_says_so(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, column(&["x"]));
    app.select("F20");
    app.dispatch(actions::ToggleAutoFilter);
    assert_eq!(filter_range(&mut app), None);
    assert!(notice_texts(&mut app).contains(&t!("filter.nothing_to_filter").to_string()));
}

#[gpui_kit::test]
fn scroll_to_the_active_cell_from_the_palette_reaches_the_grid(cx: &mut TestAppContext) {
    let mut book = Workbook::new_empty().unwrap();
    let far = CellPos::parse_a1("C500").unwrap();
    book.set_inputs(SHEET, far, &[vec!["far".to_string()]])
        .unwrap();
    let mut app = Harness::open(cx, book);
    let grid = app.update_in(|workspace, _, _| workspace.grid.clone());
    let top = |app: &mut Harness<'_>| app.update_in(|_, _, cx| grid.read(cx).view_state().top);
    app.update_in(|_, _, cx| {
        grid.update(cx, |grid, cx| {
            let selection = zenkai_grid::Selection {
                active: far,
                corner: far,
            };
            grid.restore_view(
                zenkai_grid::ViewState {
                    selection,
                    ..Default::default()
                },
                cx,
            );
        })
    });
    app.settle();
    assert_eq!(top(&mut app), RowIdx::default());
    app.dispatch(actions::TogglePalette);
    assert!(app.update_in(|workspace, _, _| workspace.palette.is_some()));
    app.dispatch(zenkai_grid::ScrollToActive);
    assert!(top(&mut app) > RowIdx::default());
}

#[gpui_kit::test]
fn a_line_break_typed_into_the_editor_paints_and_commits_a_wrapped_cell(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, column(&[""]));
    app.select("A1");
    app.press("f2");
    app.type_text("one");
    app.dispatch(zenkai_grid::InsertLineBreak);
    app.type_text("two");
    app.press("alt-enter");
    app.type_text("three");
    app.press("enter");
    assert_eq!(app.input("A1"), "one\ntwo\nthree");
    assert!(
        app.with_workbook(|workbook, sheet| workbook.cell(sheet, CellPos::default()).style.wrap)
    );
}

fn caret(app: &mut Harness<'_>) -> Option<usize> {
    app.update(|workspace, cx| workspace.grid.read(cx).editor().map(|editor| editor.caret))
}

#[gpui_kit::test]
fn home_and_end_stay_in_the_line_of_the_caret(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, column(&["one\ntwo\nthree"]));
    app.select("A1");
    app.press("f2");
    app.press("up");
    for (key, expected) in [
        ("home", 4),
        ("home", 4),
        ("end", 7),
        ("end", 7),
        ("up", 3),
        ("home", 0),
        ("end", 3),
    ] {
        app.press(key);
        assert_eq!(caret(&mut app), Some(expected), "after {key}");
    }
    app.type_text("!");
    app.press("enter");
    assert_eq!(app.input("A1"), "one!\ntwo\nthree");
}

#[gpui_kit::test]
fn end_outside_an_edit_leaves_the_selection(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, column(&["a", "b"]));
    app.select("A2");
    app.press("end");
    assert_eq!(selected_range(&mut app), Range::parse_a1("A2").unwrap());
    assert_eq!(caret(&mut app), None);
}

#[gpui_kit::test]
fn a_cell_with_windows_line_ends_is_edited_with_plain_ones(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, column(&["one\r\ntwo"]));
    app.select("A1");
    app.press("f2");
    assert_eq!(editor_text(&mut app).as_deref(), Some("one\ntwo"));
    assert_eq!(caret(&mut app), Some(7));
    app.type_text("!");
    app.press("enter");
    assert_eq!(app.input("A1"), "one\ntwo!");
}

#[gpui_kit::test]
fn an_edit_that_changes_nothing_keeps_the_windows_line_ends(cx: &mut TestAppContext) {
    for confirm in ["enter", "ctrl-enter", "tab", "f6"] {
        let mut app = Harness::open(cx, column(&["one\r\ntwo"]));
        app.select("A1");
        app.press("f2");
        app.press(confirm);
        assert_eq!(caret(&mut app), None, "{confirm} ends the edit");
        assert_eq!(app.input("A1"), "one\r\ntwo", "after {confirm}");
    }
}

fn open_palette(app: &mut Harness<'_>) {
    app.dispatch(actions::TogglePalette);
    assert!(app.update_in(|workspace, _, _| workspace.palette.is_some()));
}

fn selected_range(app: &mut Harness<'_>) -> Range {
    app.update_in(|workspace, _, cx| workspace.grid.read(cx).selection().range())
}

fn editor_text(app: &mut Harness<'_>) -> Option<String> {
    app.update_in(|workspace, _, cx| {
        workspace
            .grid
            .read(cx)
            .editor()
            .map(|editor| editor.text.clone())
    })
}

#[gpui_kit::test]
fn select_all_from_the_palette_reaches_the_grid(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, column(&["a", "b"]));
    open_palette(&mut app);
    app.dispatch(zenkai_grid::SelectAll);
    assert_eq!(
        selected_range(&mut app),
        Range::new(CellPos::default(), CellPos::new(RowIdx::LAST, ColIdx::LAST))
    );
}

#[gpui_kit::test]
fn select_column_from_the_palette_reaches_the_grid(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, column(&["a", "b"]));
    app.select("B2");
    open_palette(&mut app);
    app.dispatch(zenkai_grid::SelectColumn);
    let col = ColIdx::new(1).unwrap();
    assert_eq!(
        selected_range(&mut app),
        Range::new(
            CellPos::new(RowIdx::default(), col),
            CellPos::new(RowIdx::LAST, col)
        )
    );
}

#[gpui_kit::test]
fn select_row_from_the_palette_reaches_the_grid(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, column(&["a", "b"]));
    app.select("B2");
    open_palette(&mut app);
    app.dispatch(zenkai_grid::SelectRow);
    let row = RowIdx::new(1).unwrap();
    assert_eq!(
        selected_range(&mut app),
        Range::new(
            CellPos::new(row, ColIdx::default()),
            CellPos::new(row, ColIdx::LAST)
        )
    );
}

#[gpui_kit::test]
fn edit_cell_from_the_palette_opens_the_editor_on_the_active_cell(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, column(&["first", "second"]));
    app.select("A2");
    open_palette(&mut app);
    app.dispatch(zenkai_grid::EditCell);
    assert_eq!(editor_text(&mut app).as_deref(), Some("second"));
}

fn selection_stays_after_select_all_from_the_palette(app: &mut Harness<'_>) {
    let before = selected_range(app);
    open_palette(app);
    app.dispatch(zenkai_grid::SelectAll);
    assert_eq!(selected_range(app), before);
}

#[gpui_kit::test]
fn select_all_from_the_palette_over_a_notes_tab_leaves_the_grid_alone(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, column(&["a", "b"]));
    app.dispatch(actions::ShowWhatsNew);
    selection_stays_after_select_all_from_the_palette(&mut app);
}

#[gpui_kit::test]
fn select_all_from_the_palette_with_the_formula_bar_open_leaves_the_grid_alone(
    cx: &mut TestAppContext,
) {
    let mut app = Harness::open(cx, column(&["a", "b"]));
    app.update_in(|workspace, window, cx| workspace.open_formula_bar(window, cx));
    assert!(app.update_in(|workspace, _, _| workspace.formula_bar.is_some()));
    selection_stays_after_select_all_from_the_palette(&mut app);
}

#[gpui_kit::test]
fn select_all_from_the_palette_over_a_dialog_leaves_the_grid_alone(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, column(&["a", "b"]));
    app.dispatch(actions::FormatCells);
    assert!(app.update_in(|workspace, _, _| workspace.format_dialog.is_some()));
    selection_stays_after_select_all_from_the_palette(&mut app);
}

#[gpui_kit::test]
fn cycle_reference_from_the_palette_cycles_the_reference_being_edited(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, column(&["a"]));
    app.update_in(|workspace, _, cx| {
        workspace.grid.update(cx, |grid, cx| {
            grid.begin_edit(
                CellPos::default(),
                "=A1".to_string(),
                3,
                zenkai_grid::EditMode::Edit,
                cx,
            )
        })
    });
    open_palette(&mut app);
    app.dispatch(zenkai_grid::CycleReference);
    assert_eq!(editor_text(&mut app).as_deref(), Some("=$A$1"));
}

#[gpui_kit::test]
fn f4_inside_a_quoted_sheet_name_leaves_the_formula_alone(cx: &mut TestAppContext) {
    let formula = "='x A1'!B2";
    let mut app = Harness::open(cx, column(&["a"]));
    for (caret, expected) in [(5, formula), (formula.len(), "='x A1'!$B$2")] {
        app.update_in(|workspace, _, cx| {
            workspace.grid.update(cx, |grid, cx| {
                grid.begin_edit(
                    CellPos::default(),
                    formula.to_string(),
                    caret,
                    zenkai_grid::EditMode::Edit,
                    cx,
                )
            })
        });
        app.press("f4");
        assert_eq!(editor_text(&mut app).as_deref(), Some(expected));
    }
}

#[gpui_kit::test]
fn edit_cell_confirmed_in_the_palette_closes_it_and_types_into_the_cell(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, column(&["first"]));
    open_palette(&mut app);
    app.type_text(t!("palette.edit_cell"));
    app.press("enter");
    assert!(app.update_in(|workspace, _, _| workspace.palette.is_none()));
    let focus = app.update_in(|workspace, _, cx| workspace.grid.focus_handle(cx));
    assert!(app.is_focused(&focus));
    assert_eq!(editor_text(&mut app).as_deref(), Some("first"));
    app.type_text("more");
    assert_eq!(editor_text(&mut app).as_deref(), Some("firstmore"));
}

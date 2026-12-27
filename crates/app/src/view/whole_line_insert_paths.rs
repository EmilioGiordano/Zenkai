use gpui_kit::TestAppContext;
use zenkai_engine::{Engine, Workbook};
use zenkai_grid::Selection;
use zenkai_types::{CellPos, LineSize, Range, SheetId, StyleChange};

use super::harness::Harness;
use crate::actions;

const SHEET: SheetId = SheetId(0);

fn at(a1: &str) -> CellPos {
    CellPos::parse_a1(a1).unwrap()
}

fn range(text: &str) -> Range {
    Range::parse_a1(text).unwrap()
}

fn columns(first: &str, last: &str) -> String {
    format!("{first}1:{last}1048576")
}

fn lettered() -> Workbook {
    let mut book = Workbook::new_empty().unwrap();
    for column in "ABCDEF".chars() {
        let address = format!("{column}1");
        book.set_input(SHEET, at(&address), &address.to_lowercase())
            .unwrap();
    }
    book
}

fn bold(book: &mut Workbook, area: &str) {
    book.apply_style(SHEET, range(area), StyleChange::Bold(true))
        .unwrap();
}

fn is_bold(app: &mut Harness<'_>, cell: &str) -> bool {
    app.with_workbook(|workbook, sheet| workbook.cell(sheet, at(cell)).style.bold)
}

fn undo_depth(app: &mut Harness<'_>) -> usize {
    app.with_workbook(|workbook, _| workbook.undo_depth())
}

fn areas(app: &mut Harness<'_>) -> Vec<Range> {
    app.update(|workspace, cx| workspace.selected_areas(cx))
}

#[gpui_kit::test]
fn two_inserts_in_flight_leave_the_selection_where_it_was(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, lettered());
    let depth = undo_depth(&mut app);
    let selected = [range(&columns("B", "C")), range(&columns("F", "F"))];
    app.select_areas(&[&columns("B", "C"), &columns("F", "F")]);
    app.dispatch_unsettled(actions::InsertColumns);
    app.dispatch_unsettled(actions::InsertColumns);
    app.settle();
    assert_eq!(undo_depth(&mut app), depth + 2);
    assert_eq!(areas(&mut app), selected);
}

#[gpui_kit::test]
fn a_third_insert_in_flight_leaves_the_selection_where_it_was(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, lettered());
    let depth = undo_depth(&mut app);
    let selected = [range(&columns("B", "C")), range(&columns("F", "F"))];
    app.select_areas(&[&columns("B", "C"), &columns("F", "F")]);
    for _ in 0..3 {
        app.dispatch_unsettled(actions::InsertColumns);
    }
    app.settle();
    assert_eq!(undo_depth(&mut app), depth + 3);
    assert_eq!(areas(&mut app), selected);
    app.dispatch(actions::InsertColumns);
    assert_eq!(
        areas(&mut app),
        [range(&columns("B", "C")), range(&columns("H", "H"))]
    );
}

#[gpui_kit::test]
fn an_insert_keeps_the_active_cell_of_a_backwards_drag(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, lettered());
    let drag = Selection {
        active: at("F1"),
        corner: at("D1048576"),
    };
    app.update_in(|workspace, _, cx| {
        workspace.grid.update(cx, |grid, cx| {
            grid.select_ranges_from(drag, &[range(&columns("B", "B"))], cx)
        })
    });
    app.dispatch(actions::InsertColumns);
    let selection = app.update(|workspace, cx| workspace.grid.read(cx).selection());
    assert_eq!(selection.active, at("G1"));
    assert_eq!(selection.corner, at("E1048576"));
    assert_eq!(
        areas(&mut app),
        vec![range(&columns("E", "G")), range(&columns("B", "B"))]
    );
}

#[gpui_kit::test]
fn undoing_an_insert_over_several_areas_selects_the_original_columns(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, lettered());
    let original = [range(&columns("B", "C")), range(&columns("F", "F"))];
    app.select_areas(&[&columns("B", "C"), &columns("F", "F")]);
    app.dispatch(actions::InsertColumns);
    assert_eq!(
        areas(&mut app),
        [range(&columns("B", "C")), range(&columns("H", "H"))]
    );
    app.undo();
    assert_eq!(areas(&mut app), original);
}

#[gpui_kit::test]
fn undoing_a_session_only_ignore_after_an_insert_leaves_the_selection_alone(
    cx: &mut TestAppContext,
) {
    let book = Workbook::from_inputs_with_text(
        &[
            ["a1", "b1", "c1", "d1", "e1", "f1"]
                .map(String::from)
                .to_vec(),
            vec!["49".to_string()],
        ],
        |_| true,
    )
    .unwrap();
    let mut app = Harness::open(cx, book);
    app.update(|workspace, _| {
        if let Some(document) = workspace.documents.active_mut() {
            document.csv = Some(crate::csv_options::CsvBinding::unresolved());
        }
    });
    app.select_areas(&[&columns("B", "C"), &columns("F", "F")]);
    app.dispatch(actions::InsertColumns);
    app.select("A2");
    app.dispatch(actions::IgnoreError);
    assert!(app.with_workbook(|workbook, sheet| workbook.number_text_ignored(sheet, at("A2"))));
    let selected = [range(&columns("B", "C")), range(&columns("H", "H"))];
    app.select_areas(&[&columns("B", "C"), &columns("H", "H")]);
    app.undo();
    assert!(!app.with_workbook(|workbook, sheet| workbook.number_text_ignored(sheet, at("A2"))));
    assert_eq!(areas(&mut app), selected);
}

#[gpui_kit::test]
fn only_the_last_insert_gives_its_selection_back_on_undo(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, lettered());
    app.select_areas(&[&columns("B", "C"), &columns("F", "F")]);
    app.dispatch(actions::InsertColumns);
    app.select_areas(&[&columns("A", "A"), &columns("J", "J")]);
    app.dispatch(actions::InsertColumns);
    assert_eq!(
        areas(&mut app),
        [range(&columns("A", "A")), range(&columns("K", "K"))]
    );
    app.undo();
    assert_eq!(
        areas(&mut app),
        [range(&columns("A", "A")), range(&columns("J", "J"))]
    );
    app.undo();
    assert_eq!(
        areas(&mut app),
        [range(&columns("A", "A")), range(&columns("J", "J"))]
    );
}

#[gpui_kit::test]
fn undoing_an_insert_over_several_row_areas_selects_the_original_rows(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, lettered());
    let rows = |first: u32, last: u32| format!("A{first}:XFD{last}");
    app.select_areas(&[&rows(2, 3), &rows(6, 6)]);
    app.dispatch(actions::InsertRows);
    assert_eq!(areas(&mut app), [range(&rows(2, 3)), range(&rows(8, 8))]);
    app.undo();
    assert_eq!(areas(&mut app), [range(&rows(2, 3)), range(&rows(6, 6))]);
}

#[gpui_kit::test]
fn a_column_inserted_beside_a_text_one_keeps_the_zeros_typed_in_it(cx: &mut TestAppContext) {
    let mut book = lettered();
    book.set_number_format(SHEET, range("B1:B3"), "@").unwrap();
    let mut app = Harness::open(cx, book);
    let depth = undo_depth(&mut app);
    app.select(&columns("C", "C"));
    app.dispatch(actions::InsertColumns);
    app.select("C2");
    app.commit_to_selection("007");
    assert_eq!(undo_depth(&mut app), depth + 2);
    assert_eq!(app.input("C2"), "007");
    let format_of = |app: &mut Harness<'_>, cell: &str| {
        app.with_workbook(|workbook, sheet| workbook.cell(sheet, at(cell)).style.num_fmt)
    };
    assert_eq!(format_of(&mut app, "C3"), "@");
    app.undo();
    app.undo();
    assert_eq!(app.input("C1"), "c1");
    assert_ne!(format_of(&mut app, "C3"), "@");
    assert_eq!(format_of(&mut app, "B3"), "@");
}

// Each area makes 10 million formatted cells, under the limit, and both together pass it.
#[gpui_kit::test]
fn areas_that_together_make_too_many_formatted_cells_change_nothing(cx: &mut TestAppContext) {
    let mut book = Workbook::new_empty().unwrap();
    bold(&mut book, "A1:GR1");
    bold(&mut book, "A50002:GR50002");
    let mut app = Harness::open(cx, book);
    app.select("A3");
    app.commit_to_selection("undone");
    app.undo();
    let depth = undo_depth(&mut app);
    let selected = ["A2:XFD50001", "A50003:XFD100002"];
    app.select_areas(&selected);
    app.dispatch(actions::InsertRows);
    assert_eq!(undo_depth(&mut app), depth);
    assert_eq!(areas(&mut app), selected.map(range));
    assert!(!is_bold(&mut app, "A2") && !is_bold(&mut app, "A50003"));
    assert!(is_bold(&mut app, "A1") && is_bold(&mut app, "A50002"));
    app.dispatch(actions::Redo);
    assert_eq!(app.input("A3"), "undone");
}

#[gpui_kit::test]
fn each_area_takes_the_format_beside_it_and_undoes_and_redoes_in_one_step(cx: &mut TestAppContext) {
    let mut book = lettered();
    book.set_number_format(SHEET, range("B1:B3"), "@").unwrap();
    bold(&mut book, "E1:E1048576");
    let mut app = Harness::open(cx, book);
    let depth = undo_depth(&mut app);
    let look = |app: &mut Harness<'_>| {
        app.with_workbook(|workbook, sheet| {
            ["B2", "C2", "D2", "E2", "F2", "G2", "H2", "I2", "J2"].map(|cell| {
                let style = workbook.cell(sheet, at(cell)).style;
                (style.num_fmt == "@", style.bold)
            })
        })
    };
    let start = look(&mut app);
    app.select_areas(&[&columns("C", "D"), &columns("F", "F")]);
    app.dispatch(actions::InsertColumns);
    assert_eq!(undo_depth(&mut app), depth + 1);
    let inserted = look(&mut app);
    let (none, text, bolded) = ((false, false), (true, false), (false, true));
    assert_eq!(
        inserted,
        [text, text, text, none, none, bolded, bolded, none, none]
    );
    app.undo();
    assert_eq!(look(&mut app), start);
    app.dispatch(actions::Redo);
    assert_eq!(look(&mut app), inserted);
    assert_eq!(undo_depth(&mut app), depth + 1);
}

#[gpui_kit::test]
fn a_date_typed_in_a_column_inserted_beside_a_formatted_one_widens_it(cx: &mut TestAppContext) {
    for default in [None, Some(70.0)] {
        let mut book = lettered();
        if let Some(width) = default {
            book.set_default_column_width(SHEET, width).unwrap();
        }
        book.set_number_format(SHEET, range(&columns("B", "B")), "yyyy-mm-dd")
            .unwrap();
        let mut app = Harness::open(cx, book);
        let size = |app: &mut Harness<'_>, cell: &str| -> LineSize {
            app.with_workbook(|workbook, sheet| workbook.column_sizes(sheet, &[at(cell).col])[0])
        };
        app.select(&columns("C", "C"));
        app.dispatch(actions::InsertColumns);
        let inserted = size(&mut app, "C1");
        assert_eq!(inserted, size(&mut app, "H1"));
        app.select("C2");
        app.type_text("2024-01-02");
        app.press("enter");
        assert_eq!(app.input("C2"), "2024-01-02");
        assert!(size(&mut app, "C1").pixels > inserted.pixels);
        app.undo();
        assert_eq!(size(&mut app, "C1"), inserted);
    }
}

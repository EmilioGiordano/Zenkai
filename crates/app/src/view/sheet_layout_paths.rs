use gpui_kit::TestAppContext;
use zenkai_engine::{Engine, EngineError, Workbook};
use zenkai_grid::Layout;
use zenkai_types::{CellPos, ColIdx, Range, RowIdx, SheetId, ShownValues};

use super::harness::Harness;
use crate::actions;

const SHEET: SheetId = SheetId(0);
const ROWS_COMPARED: i64 = 60;
const COLUMNS_COMPARED: i64 = 30;

fn at(a1: &str) -> CellPos {
    CellPos::parse_a1(a1).unwrap()
}

fn area(a1: &str) -> Range {
    Range::parse_a1(a1).unwrap()
}

// A list with a filter that hides nothing, a tall row 3, a wide column B, row 5 and column E
// hidden, a number in F1 and a long text in A20.
fn sized() -> Workbook {
    let mut book = Workbook::new_empty().unwrap();
    let rows: Vec<Vec<String>> = (1..=8)
        .map(|row| {
            vec![
                format!("name {row}"),
                (row % 2).to_string(),
                row.to_string(),
            ]
        })
        .collect();
    book.set_inputs(SHEET, CellPos::default(), &rows).unwrap();
    book.set_input(SHEET, at("F1"), "123456789.5").unwrap();
    book.set_input(
        SHEET,
        at("A20"),
        "a text much longer than its column is wide",
    )
    .unwrap();
    book.set_row_height(SHEET, at("A3").row, 40.0).unwrap();
    book.set_column_width(SHEET, at("B1").col, 100.0).unwrap();
    book.set_rows_hidden(SHEET, area("A5"), true).unwrap();
    book.set_columns_hidden(SHEET, area("E1"), true).unwrap();
    book.toggle_auto_filter(SHEET, area("A1:C8")).unwrap();
    book
}

fn write(
    app: &mut Harness<'_>,
    change: impl FnOnce(&mut Workbook) -> Result<(), EngineError> + Send + 'static,
) {
    let queued = app.update_in_window(|workspace, window, cx| workspace.edit(window, cx, change));
    assert!(queued);
}

fn layout_address(app: &mut Harness<'_>) -> usize {
    app.update(|workspace, cx| {
        std::ptr::from_ref::<Layout>(workspace.grid.read(cx).layout()) as usize
    })
}

fn sizes_in(layout: &Layout) -> (Vec<f32>, Vec<f32>) {
    let rows = (0..ROWS_COMPARED).map(|row| layout.row_height(RowIdx::clamped(row)));
    let columns = (0..COLUMNS_COMPARED).map(|col| layout.col_width(ColIdx::clamped(col)));
    (rows.collect(), columns.collect())
}

// What the grid draws, once checked against what the workbook says.
fn shown_sizes(app: &mut Harness<'_>, after: &str) -> (Vec<f32>, Vec<f32>) {
    let shown = app.update(|workspace, cx| sizes_in(workspace.grid.read(cx).layout()));
    let held = app.with_workbook(|book, sheet| sizes_in(&Layout::from_sizes(&book.sizes(sheet))));
    assert_eq!(shown, held, "{after}");
    shown
}

#[gpui_kit::test]
fn an_edit_that_changes_no_size_keeps_the_layout(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, sized());
    let built = layout_address(&mut app);

    app.select("A1");
    app.type_text("5");
    app.press("enter");
    assert_eq!(app.input("A1"), "5");
    assert_eq!(layout_address(&mut app), built, "typing");

    app.select("A1");
    app.dispatch(actions::ToggleBold);
    assert_eq!(layout_address(&mut app), built, "a style");

    app.undo();
    app.undo();
    assert_eq!(app.input("A1"), "name 1");
    assert_eq!(layout_address(&mut app), built, "undo");

    app.dispatch(actions::Redo);
    assert_eq!(app.input("A1"), "5");
    assert_eq!(layout_address(&mut app), built, "redo");

    write(&mut app, |book| book.clear(SHEET, area("A1:C2")));
    assert_eq!(layout_address(&mut app), built, "a clear");
}

#[gpui_kit::test]
fn freezing_panes_reaches_the_grid_without_a_new_layout(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, sized());
    let built = layout_address(&mut app);
    let frozen_columns = |app: &mut Harness<'_>| {
        app.update(|workspace, cx| workspace.grid.read(cx).runs_window().frozen_cols)
    };
    write(&mut app, |book| book.set_frozen(SHEET, 2, 3));
    assert_eq!(frozen_columns(&mut app), 3);
    assert_eq!(layout_address(&mut app), built);
    app.undo();
    assert_eq!(frozen_columns(&mut app), 0);
    assert_eq!(layout_address(&mut app), built);
}

#[gpui_kit::test]
fn a_sheet_nobody_resized_comes_back_with_the_layout_it_had(cx: &mut TestAppContext) {
    let mut book = sized();
    let second = book.add_sheet().unwrap();
    book.set_row_height(second, at("A2").row, 60.0).unwrap();
    let mut app = Harness::open(cx, book);
    let first_built = layout_address(&mut app);
    app.type_text("5");
    app.press("enter");

    app.dispatch(actions::NextSheet);
    let second_built = layout_address(&mut app);
    assert_ne!(second_built, first_built);
    shown_sizes(&mut app, "the second sheet");
    app.type_text("6");
    app.press("enter");
    assert_eq!(layout_address(&mut app), second_built);

    app.dispatch(actions::PreviousSheet);
    assert_eq!(layout_address(&mut app), first_built);
    shown_sizes(&mut app, "the first sheet");
}

type Change = fn(&mut Harness<'_>);

fn on(app: &mut Harness<'_>, cells: &str, action: impl gpui_kit::Action) {
    app.select(cells);
    app.dispatch(action);
}

fn filter_by_zero(book: &mut Workbook) -> Result<(), EngineError> {
    let shown = ShownValues {
        values: vec!["0".to_string()],
        blanks: false,
    };
    book.set_column_filter(SHEET, at("B1").col, Some(shown))
}

const CHANGES: [(&str, Change); 26] = [
    ("a row height", |app| {
        write(app, |book| book.set_row_height(SHEET, at("A2").row, 50.0))
    }),
    ("the height of a row that had one", |app| {
        write(app, |book| book.set_row_height(SHEET, at("A3").row, 50.0))
    }),
    ("several row heights", |app| {
        write(app, |book| {
            book.set_row_heights(SHEET, &[(at("A2").row, 50.0), (at("A9").row, 70.0)])
        })
    }),
    ("fitted row heights", |app| {
        write(app, |book| {
            book.fit_row_heights(SHEET, &[(at("A2").row, 50.0)])
        })
    }),
    ("the default row height", |app| {
        write(app, |book| book.set_default_row_height(SHEET, 30.0))
    }),
    ("a column width", |app| {
        write(app, |book| {
            book.set_column_width(SHEET, at("A1").col, 150.0)
        })
    }),
    ("several column widths", |app| {
        write(app, |book| {
            book.set_column_widths(SHEET, &[(at("A1").col, at("C1").col, 150.0)])
        })
    }),
    ("the default column width", |app| {
        write(app, |book| book.set_default_column_width(SHEET, 90.0))
    }),
    ("auto fit of a row", |app| {
        on(app, "A3", actions::AutoFitRowHeight)
    }),
    ("auto fit of a column", |app| {
        on(app, "A1:A1048576", actions::AutoFitColumnWidth)
    }),
    ("hidden rows", |app| on(app, "A7:A8", actions::HideRows)),
    ("shown rows", |app| on(app, "A4:A6", actions::UnhideRows)),
    ("hidden columns", |app| {
        on(app, "B1:C1", actions::HideColumns)
    }),
    ("shown columns", |app| {
        on(app, "D1:F1", actions::UnhideColumns)
    }),
    ("inserted rows", |app| {
        on(app, "A2:XFD2", actions::InsertRows)
    }),
    ("deleted rows", |app| {
        on(app, "A2:XFD2", actions::DeleteRows)
    }),
    ("inserted columns", |app| {
        on(app, "A1:A1048576", actions::InsertColumns)
    }),
    ("deleted columns", |app| {
        on(app, "A1:A1048576", actions::DeleteColumns)
    }),
    ("a filter", |app| write(app, filter_by_zero)),
    ("a cleared filter", |app| {
        write(app, filter_by_zero);
        shown_sizes(app, "the filter to clear");
        app.dispatch(actions::ClearAllFilters)
    }),
    ("a filter turned off", |app| {
        write(app, filter_by_zero);
        shown_sizes(app, "the filter to turn off");
        write(app, |book| book.toggle_auto_filter(SHEET, area("A1:C8")))
    }),
    ("a text of several lines", |app| {
        write(app, |book| {
            book.set_input(SHEET, at("A9"), "one\ntwo\nthree")
        })
    }),
    ("wrapped text", |app| {
        on(app, "A20", actions::ToggleWrapText)
    }),
    ("vertical text", |app| {
        on(app, "A20", actions::RotateVerticalText)
    }),
    ("a wider number format", |app| {
        on(app, "F1", actions::FormatCurrency)
    }),
    ("rows moved by an edit of two steps", |app| {
        write(app, |book| {
            book.insert_rows(SHEET, at("A2").row, 3)?;
            book.set_rows_hidden(SHEET, area("A2"), true)
        })
    }),
];

#[gpui_kit::test]
fn every_change_of_a_size_reaches_the_grid_with_its_undo_and_redo(cx: &mut TestAppContext) {
    for (name, change) in CHANGES {
        let mut app = Harness::open(cx, sized());
        let before = shown_sizes(&mut app, "the open workbook");
        change(&mut app);
        let after = shown_sizes(&mut app, name);
        assert_ne!(after, before, "{name} changes a size");
        app.undo();
        let undone = shown_sizes(&mut app, &format!("undo of {name}"));
        assert_ne!(undone, after, "undo of {name}");
        app.dispatch(actions::Redo);
        let redone = shown_sizes(&mut app, &format!("redo of {name}"));
        assert_eq!(redone, after, "redo of {name}");
    }
}

fn check_every_sheet(app: &mut Harness<'_>, after: &str) {
    let count = app.with_workbook(|book, _| book.sheets().len());
    for _ in 0..count {
        app.dispatch(actions::PreviousSheet);
    }
    for _ in 0..count {
        shown_sizes(app, after);
        app.dispatch(actions::NextSheet);
    }
}

#[gpui_kit::test]
fn sheets_that_take_another_place_are_drawn_with_their_own_sizes(cx: &mut TestAppContext) {
    let mut book = Workbook::new_empty().unwrap();
    book.add_sheet().unwrap();
    book.add_sheet().unwrap();
    for (sheet, width) in [(0, 70.0), (1, 90.0), (2, 110.0)] {
        book.set_column_width(SheetId(sheet), ColIdx::default(), width)
            .unwrap();
    }
    let mut app = Harness::open(cx, book);
    check_every_sheet(&mut app, "the open workbook");
    let changes: [(&str, Change); 6] = [
        ("a move", |app| {
            write(app, |book| book.move_sheet(SHEET, 2));
        }),
        ("a delete", |app| {
            write(app, |book| book.delete_sheet(SHEET));
        }),
        ("a copy", |app| {
            write(app, |book| book.duplicate_sheet(SHEET));
        }),
        ("a new sheet", |app| {
            write(app, |book| book.add_sheet().map(|_| ()));
        }),
        ("a hidden sheet", |app| {
            write(app, |book| book.hide_sheet(SHEET));
        }),
        ("a size on a sheet off screen", |app| {
            app.dispatch(actions::NextSheet);
            app.dispatch(actions::NextSheet);
            write(app, |book| {
                book.set_column_width(SHEET, ColIdx::default(), 130.0)
            });
        }),
    ];
    for (name, change) in changes {
        change(&mut app);
        check_every_sheet(&mut app, name);
        app.undo();
        check_every_sheet(&mut app, &format!("undo of {name}"));
    }
}

#[gpui_kit::test]
fn a_workbook_resized_off_screen_comes_back_with_its_new_sizes(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, sized());
    app.type_text("5");
    app.press("enter");
    let first = app.update(|workspace, _| workspace.documents.active_id().unwrap());
    app.dispatch(actions::NewWorkbook);
    assert_ne!(
        app.update(|workspace, _| workspace.documents.active_id()),
        Some(first)
    );
    shown_sizes(&mut app, "the new workbook");

    app.update_in_window(|workspace, window, cx| {
        workspace.edit_document(first, window, cx, |book| {
            book.set_row_height(SHEET, RowIdx::default(), 60.0)
        })
    });
    shown_sizes(&mut app, "an edit of the other workbook");
    app.update_in_window(|workspace, window, cx| workspace.switch_to(first, window, cx));
    let (rows, _) = shown_sizes(&mut app, "the workbook edited off screen");
    assert_eq!(rows[0], 60.0);
}

#[gpui_kit::test]
fn a_dragged_border_is_drawn_where_the_workbook_left_it(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, sized());
    let (before, _) = shown_sizes(&mut app, "the open workbook");
    let border = app.row_border(3);
    let to = gpui_kit::point(border.x, border.y + gpui_kit::px(25.0));
    app.mouse_press_at(border, 1);
    app.mouse_drag_to(to);
    app.mouse_release_at(to, 1);
    let (dragged, _) = shown_sizes(&mut app, "the drag");
    assert_eq!(dragged[2], before[2] + 25.0);
    app.undo();
    let (undone, _) = shown_sizes(&mut app, "undo of the drag");
    assert_eq!(undone, before);

    app.select("A1");
    app.type_text("5");
    app.press("enter");
    let (typed, _) = shown_sizes(&mut app, "typing after the drag");
    assert_eq!(typed, before);
    app.update_in_window(|workspace, window, cx| {
        workspace.edit(window, cx, |book| {
            book.insert_rows(SHEET, RowIdx::default(), 1)
        })
    });
    let inserted = app.with_workbook(|book, sheet| {
        book.row_sizes(sheet, &[at("A4").row])
            .first()
            .map(|size| size.pixels)
    });
    assert_eq!(inserted, Some(before[2]));
    shown_sizes(&mut app, "a line inserted after the drag");
}

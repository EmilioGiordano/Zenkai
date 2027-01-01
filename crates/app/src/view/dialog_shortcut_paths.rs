use std::path::Path;

use gpui_kit::{Action, Pixels, Point, TestAppContext, point, px};
use zenkai_engine::{Engine, Workbook};
use zenkai_types::{CellPos, Range, SheetId, WorkbookId};

use super::calm_panels_paths::with_a_pending_review;
use super::harness::Harness;
use crate::actions;

const FIRST: SheetId = SheetId(0);

// Shortcuts that change cells, or what is selected or shown of them.
const CELL_KEYS: [&str; 20] = [
    "ctrl-g",
    "f5",
    "ctrl-b",
    "ctrl-5",
    "ctrl-%",
    "ctrl-&",
    "ctrl->",
    "ctrl-;",
    "ctrl-shift-;",
    "ctrl-d",
    "ctrl-r",
    "alt-=",
    "ctrl-9",
    "ctrl-0",
    "ctrl-*",
    "ctrl-]",
    "ctrl-`",
    "alt-f1",
    "ctrl-z",
    "ctrl-y",
];

// Shortcuts that change the sheets or the open workbooks, or open another dialog.
const WORKBOOK_KEYS: [&str; 14] = [
    "ctrl-pagedown",
    "shift-f11",
    "ctrl-=",
    "ctrl-1",
    "ctrl-shift-f",
    "ctrl-alt-g",
    "ctrl-n",
    "ctrl-tab",
    "ctrl-e",
    "ctrl-alt-n",
    "ctrl-alt-shift-k",
    "ctrl-alt-shift-u",
    "ctrl-s",
    "ctrl-w",
];

#[derive(Debug, PartialEq)]
struct Behind {
    inputs: Vec<String>,
    edits: usize,
    sheets: usize,
    sheet: SheetId,
    areas: Vec<Range>,
    documents: usize,
    document: Option<WorkbookId>,
    spaces: usize,
    dirty: bool,
    zoom: f32,
    editing: bool,
    asking: bool,
    formulas_shown: bool,
    chart: bool,
    name_box: bool,
    format_dialog: bool,
    generate: bool,
    close_dialog: bool,
    space_panel: bool,
    search: bool,
}

fn behind(app: &mut Harness<'_>) -> Behind {
    let (inputs, edits, sheets, sheet) = app.with_workbook(|book, sheet| {
        let inputs = ["A1", "A2", "A3", "A4", "B1", "B2", "C1"]
            .map(|a1| book.input(FIRST, CellPos::parse_a1(a1).unwrap()))
            .to_vec();
        (inputs, book.undo_depth(), book.sheets().len(), sheet)
    });
    app.update(|workspace, cx| Behind {
        inputs,
        edits,
        sheets,
        sheet,
        areas: workspace.selected_areas(cx),
        documents: workspace.documents.iter().count(),
        document: workspace.documents.active_id(),
        spaces: workspace.documents.spaces().iter().count(),
        dirty: workspace.documents.active().unwrap().dirty,
        zoom: workspace.grid.read(cx).zoom(),
        editing: workspace.user_is_editing(cx),
        asking: workspace.prompts.blocks_input(),
        formulas_shown: workspace.show_formulas,
        chart: workspace.chart.is_some(),
        name_box: workspace.go_to.is_some(),
        format_dialog: workspace.format_dialog.is_some(),
        generate: workspace.generate.is_some(),
        close_dialog: workspace.close_dialog.is_some(),
        space_panel: workspace.space_panel.is_some(),
        search: workspace.search.is_some(),
    })
}

// Two sheets and a second workbook, with edits to undo and another to redo. B2 has a cell on
// each side for the fills, a formula that reads it, and a style that F4 would repeat.
fn edited(cx: &mut TestAppContext) -> Harness<'_> {
    let mut book = Workbook::new_empty().unwrap();
    for (a1, text) in [
        ("A1", "1"),
        ("A2", "2"),
        ("B1", "=A1*2"),
        ("B2", "5"),
        ("C1", "=B2"),
    ] {
        book.set_input(FIRST, CellPos::parse_a1(a1).unwrap(), text)
            .unwrap();
    }
    book.add_sheet().unwrap();
    let mut app = Harness::open(cx, book);
    app.dispatch(actions::NewWorkbook);
    app.dispatch(actions::PreviousDocument);
    app.select("A1");
    app.dispatch(actions::ToggleBold);
    app.select("A3");
    app.commit_to_selection("3");
    app.select("A4");
    app.commit_to_selection("4");
    app.undo();
    app.select("B2");
    app
}

fn open_csv(app: &mut Harness<'_>, directory: &Path) {
    let path = directory.join("book.csv");
    std::fs::write(&path, "a,b\n1,2\n").unwrap();
    app.update_in_window(|workspace, window, cx| workspace.open_path(path, window, cx));
    app.settle();
    assert!(previews_csv(app));
}

fn previews_csv(app: &mut Harness<'_>) -> bool {
    app.update(|workspace, _| workspace.csv_preview.is_some())
}

fn a_modal_is_open(app: &mut Harness<'_>) -> bool {
    app.update(|workspace, _| workspace.a_modal_is_open())
}

// Issue 985: the name box opened behind the dialog, and the text after it went to a cell.
#[gpui_kit::test]
fn what_is_typed_after_ctrl_g_over_the_csv_dialog_stays_out_of_the_cells(cx: &mut TestAppContext) {
    let directory = tempfile::tempdir().unwrap();
    let mut app = edited(cx);
    let before = behind(&mut app);
    open_csv(&mut app, directory.path());
    let preview = app
        .update(|workspace, cx| workspace.csv_preview_focus(cx))
        .unwrap();
    app.press("ctrl-g");
    assert!(app.contains_focus(&preview));
    app.type_text("A1");
    assert_eq!(behind(&mut app), before);
    assert!(previews_csv(&mut app));
}

#[gpui_kit::test]
fn no_shortcut_reaches_the_workbook_behind_the_csv_dialog(cx: &mut TestAppContext) {
    let directory = tempfile::tempdir().unwrap();
    let mut app = edited(cx);
    let before = behind(&mut app);
    open_csv(&mut app, directory.path());
    for keys in CELL_KEYS.into_iter().chain(WORKBOOK_KEYS) {
        app.press(keys);
        assert_eq!(behind(&mut app), before, "{keys}");
        assert!(previews_csv(&mut app), "{keys}");
        assert!(!app.asks_for_a_path(), "{keys}");
    }
}

#[gpui_kit::test]
fn no_shortcut_changes_the_cells_behind_a_dialog_of_the_sheet(cx: &mut TestAppContext) {
    let openers: [fn() -> Box<dyn Action>; 9] = [
        || Box::new(actions::FormatCells),
        || Box::new(actions::RowHeight),
        || Box::new(actions::MoveOrCopySheet),
        || Box::new(actions::TabColor),
        || Box::new(actions::FillSeries),
        || Box::new(actions::TextToColumns),
        || Box::new(actions::GenerateData),
        || Box::new(actions::CondGreaterThan),
        || Box::new(actions::CustomizeSpace),
    ];
    let mut app = edited(cx);
    for open in openers {
        let name = open().name();
        app.dispatch_boxed(open());
        assert!(a_modal_is_open(&mut app), "{name}");
        let before = behind(&mut app);
        for keys in CELL_KEYS {
            app.press(keys);
            assert_eq!(behind(&mut app), before, "{keys} over {name}");
        }
        app.press("escape");
        assert!(!a_modal_is_open(&mut app), "{name}");
    }
}

// A cell far from every dialog once the window is large.
fn beside_the_dialogs(app: &mut Harness<'_>) -> Point<Pixels> {
    app.resize(1800.0, 1000.0);
    let grid = app.drawn_bounds("grid").unwrap();
    point(grid.right() - px(80.0), grid.bottom() - px(80.0))
}

fn assert_a_click_selects_a_cell(app: &mut Harness<'_>, at: Point<Pixels>) {
    let before = behind(app).areas;
    app.click_at(at);
    assert_ne!(behind(app).areas, before);
}

// Issue 1198: the click gave the focus to the grid, and the text after it went to a cell.
#[gpui_kit::test]
fn a_click_beside_the_csv_dialog_leaves_the_keys_in_it(cx: &mut TestAppContext) {
    let directory = tempfile::tempdir().unwrap();
    let mut app = edited(cx);
    let beside = beside_the_dialogs(&mut app);
    let before = behind(&mut app);
    open_csv(&mut app, directory.path());
    let preview = app
        .update(|workspace, cx| workspace.csv_preview_focus(cx))
        .unwrap();
    app.click_at(beside);
    assert!(app.contains_focus(&preview));
    app.type_text("7");
    assert_eq!(behind(&mut app), before);
    app.press("escape");
    assert!(!previews_csv(&mut app));
    assert_eq!(behind(&mut app), before);
    assert_a_click_selects_a_cell(&mut app, beside);
}

#[gpui_kit::test]
fn a_click_beside_a_dialog_leaves_the_keys_in_it(cx: &mut TestAppContext) {
    let openers: [fn() -> Box<dyn Action>; 10] = [
        || Box::new(actions::FormatCells),
        || Box::new(actions::RowHeight),
        || Box::new(actions::ColumnWidth),
        || Box::new(actions::FillSeries),
        || Box::new(actions::TextToColumns),
        || Box::new(actions::CondGreaterThan),
        || Box::new(actions::GoalSeek),
        || Box::new(actions::RemoveDuplicates),
        || Box::new(actions::CloseDocument),
        || Box::new(actions::PasteSpecial),
    ];
    let mut app = edited(cx);
    let beside = beside_the_dialogs(&mut app);
    app.dispatch(actions::Copy);
    for open in openers {
        let name = open().name();
        app.dispatch_boxed(open());
        assert!(a_modal_is_open(&mut app), "{name}");
        let before = behind(&mut app);
        app.click_at(beside);
        app.type_text("7");
        assert!(a_modal_is_open(&mut app), "{name}");
        assert_eq!(behind(&mut app), before, "{name}");
        app.press("escape");
        assert!(!a_modal_is_open(&mut app), "{name}");
    }
    assert_a_click_selects_a_cell(&mut app, beside);
}

#[gpui_kit::test]
fn a_click_beside_a_dialog_that_it_closes_selects_no_cell(cx: &mut TestAppContext) {
    let openers: [fn() -> Box<dyn Action>; 5] = [
        || Box::new(actions::MoveOrCopySheet),
        || Box::new(actions::TabColor),
        || Box::new(actions::UnhideSheet),
        || Box::new(actions::GenerateData),
        || Box::new(actions::CustomizeSpace),
    ];
    let mut app = edited(cx);
    let beside = beside_the_dialogs(&mut app);
    app.dispatch(actions::NextSheet);
    app.dispatch(actions::HideSheet);
    let before = behind(&mut app);
    for open in openers {
        let name = open().name();
        app.dispatch_boxed(open());
        assert!(a_modal_is_open(&mut app), "{name}");
        app.click_at(beside);
        assert!(!a_modal_is_open(&mut app), "{name}");
        assert_eq!(behind(&mut app), before, "{name}");
    }
    assert_a_click_selects_a_cell(&mut app, beside);
}

#[gpui_kit::test]
fn deleting_the_space_being_customized_closes_its_dialog(cx: &mut TestAppContext) {
    let mut app = edited(cx);
    app.dispatch(actions::NewSpace);
    app.press("escape");
    app.dispatch(actions::CustomizeSpace);
    assert!(a_modal_is_open(&mut app));
    app.dispatch(actions::DeleteSpace);
    assert_eq!(behind(&mut app).spaces, 1);
    assert!(!a_modal_is_open(&mut app));
    let before = behind(&mut app);
    app.dispatch(actions::Undo);
    assert_eq!(behind(&mut app).edits + 1, before.edits);
}

// The palette opens over a dialog, and its commands do not come from a key.
#[gpui_kit::test]
fn a_command_of_the_palette_stays_out_of_the_cells_behind_a_dialog(cx: &mut TestAppContext) {
    let mut app = edited(cx);
    app.dispatch(actions::FormatCells);
    let before = behind(&mut app);
    app.dispatch(actions::GoTo);
    app.dispatch(actions::ClearAll);
    app.dispatch(actions::InsertRows);
    app.dispatch(actions::SortDescending);
    app.dispatch(zenkai_grid::CycleReference);
    assert_eq!(behind(&mut app), before);
}

#[gpui_kit::test]
fn the_format_painter_does_not_paint_behind_a_dialog(cx: &mut TestAppContext) {
    let mut app = edited(cx);
    app.select("A1");
    app.dispatch(actions::FormatPainter);
    app.select("B2");
    app.dispatch(actions::FormatCells);
    let before = behind(&mut app);
    app.dispatch(actions::PaintFormat);
    assert_eq!(behind(&mut app), before);
}

#[gpui_kit::test]
fn the_change_of_an_agent_is_not_rejected_behind_a_dialog(cx: &mut TestAppContext) {
    let mut app = with_a_pending_review(cx);
    app.select("A1");
    app.dispatch(actions::FormatCells);
    assert!(a_modal_is_open(&mut app));
    for keys in ["alt-j", "alt-shift-j"] {
        app.press(keys);
        assert_eq!((app.input("A1"), app.input("B1")), ("9".into(), "8".into()));
    }
    app.press("escape");
    app.press("alt-shift-j");
    assert_eq!((app.input("A1"), app.input("B1")), ("1".into(), "2".into()));
}

#[gpui_kit::test]
fn the_shortcuts_work_again_once_the_csv_dialog_is_closed(cx: &mut TestAppContext) {
    let directory = tempfile::tempdir().unwrap();
    let mut app = edited(cx);
    open_csv(&mut app, directory.path());
    app.press("ctrl-shift-p");
    assert!(app.update(|workspace, _| workspace.palette.is_some()));
    app.press("escape");
    app.press("escape");
    assert!(!previews_csv(&mut app));
    app.press("ctrl-g");
    app.type_text("A1");
    app.press("enter");
    assert_eq!(behind(&mut app).areas, [Range::parse_a1("A1").unwrap()]);
}

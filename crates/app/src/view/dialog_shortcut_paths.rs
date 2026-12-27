use std::path::Path;

use gpui_kit::{Action, TestAppContext};
use zenkai_engine::{Engine, Workbook};
use zenkai_types::{CellPos, Range, SheetId};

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
const WORKBOOK_KEYS: [&str; 10] = [
    "ctrl-pagedown",
    "shift-f11",
    "ctrl-=",
    "ctrl-1",
    "ctrl-shift-f",
    "ctrl-alt-g",
    "ctrl-n",
    "ctrl-tab",
    "ctrl-w",
    "ctrl-s",
];

#[derive(Debug, PartialEq)]
struct Behind {
    inputs: Vec<String>,
    edits: usize,
    sheets: usize,
    sheet: SheetId,
    areas: Vec<Range>,
    documents: usize,
    dirty: bool,
    formulas_shown: bool,
    chart: bool,
    name_box: bool,
    format_dialog: bool,
    generate: bool,
}

fn behind(app: &mut Harness<'_>) -> Behind {
    let (inputs, edits, sheets, sheet) = app.with_workbook(|book, sheet| {
        let inputs = ["A1", "A2", "A3", "A4", "B1", "B2"]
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
        dirty: workspace.documents.active().unwrap().dirty,
        formulas_shown: workspace.show_formulas,
        chart: workspace.chart.is_some(),
        name_box: workspace.go_to.is_some(),
        format_dialog: workspace.format_dialog.is_some(),
        generate: workspace.generate.is_some(),
    })
}

// Two sheets, with an edit to undo and another to redo.
fn edited(cx: &mut TestAppContext) -> Harness<'_> {
    let mut book = Workbook::new_empty().unwrap();
    for (a1, text) in [("A1", "1"), ("A2", "2"), ("B1", "=A1*2")] {
        book.set_input(FIRST, CellPos::parse_a1(a1).unwrap(), text)
            .unwrap();
    }
    book.add_sheet().unwrap();
    let mut app = Harness::open(cx, book);
    app.select("A3");
    app.commit_to_selection("3");
    app.select("A4");
    app.commit_to_selection("4");
    app.undo();
    app.select("A2");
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
    }
}

#[gpui_kit::test]
fn no_shortcut_changes_the_cells_behind_a_dialog_of_the_sheet(cx: &mut TestAppContext) {
    let openers: [fn() -> Box<dyn Action>; 8] = [
        || Box::new(actions::FormatCells),
        || Box::new(actions::RowHeight),
        || Box::new(actions::MoveOrCopySheet),
        || Box::new(actions::TabColor),
        || Box::new(actions::FillSeries),
        || Box::new(actions::TextToColumns),
        || Box::new(actions::GenerateData),
        || Box::new(actions::CondGreaterThan),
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
    assert_eq!(behind(&mut app), before);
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
    app.type_text("B2");
    app.press("enter");
    assert_eq!(behind(&mut app).areas, [Range::parse_a1("B2").unwrap()]);
}

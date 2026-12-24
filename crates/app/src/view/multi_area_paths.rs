use gpui_kit::{Action, ClipboardItem, TestAppContext};
use zenkai_engine::{Engine, Workbook};
use zenkai_i18n::t;
use zenkai_types::{
    CellPos, DEFAULT_COL_WIDTH, FontName, FontSize, HAlign, Rotation, SheetId, StyleChange,
};

use super::Severity;
use super::harness::Harness;
use crate::actions;
use crate::format_painter::FormatPainter;

const SHEET: SheetId = SheetId(0);

fn at(a1: &str) -> CellPos {
    CellPos::parse_a1(a1).unwrap()
}

// A1:A2 and C1:C2 hold numbers; E1 is outside both areas.
fn two_columns() -> Workbook {
    let mut book = Workbook::new_empty().unwrap();
    for (cell, text) in [
        ("A1", "1"),
        ("A2", "2"),
        ("C1", "3"),
        ("C2", "4"),
        ("E1", "5"),
    ] {
        book.set_input(SHEET, at(cell), text).unwrap();
    }
    book
}

fn inputs(app: &mut Harness<'_>) -> Vec<String> {
    ["A1", "A2", "C1", "C2", "E1"]
        .iter()
        .map(|cell| app.input(cell))
        .collect()
}

fn is_bold(app: &mut Harness<'_>, a1: &str) -> bool {
    app.with_workbook(|workbook, sheet| workbook.cell(sheet, at(a1)).style.bold)
}

fn area_count(app: &mut Harness<'_>) -> usize {
    app.update(|workspace, cx| workspace.selected_areas(cx).len())
}

#[gpui_kit::test]
fn delete_after_select_dependents_clears_both_areas_and_one_undo_restores_them(
    cx: &mut TestAppContext,
) {
    let mut book = Workbook::new_empty().unwrap();
    for (cell, text) in [("A1", "7"), ("B2", "=A1"), ("D5", "=A1*2")] {
        book.set_input(SHEET, at(cell), text).unwrap();
    }
    let mut app = Harness::open(cx, book);
    app.select("A1");
    app.press("ctrl-]");
    assert_eq!(area_count(&mut app), 2);
    app.press("delete");
    assert_eq!(app.input("B2"), "");
    assert_eq!(app.input("D5"), "");
    assert_eq!(app.input("A1"), "7");
    app.undo();
    assert_eq!(app.input("B2"), "=A1");
    assert_eq!(app.input("D5"), "=A1*2");
}

#[gpui_kit::test]
fn delete_clears_every_area_and_one_undo_restores_them_all(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, two_columns());
    app.select_areas(&["A1:A2", "C1:C2"]);
    app.press("delete");
    assert_eq!(inputs(&mut app), ["", "", "", "", "5"]);
    app.undo();
    assert_eq!(inputs(&mut app), ["1", "2", "3", "4", "5"]);
}

// A1:A2 hold numbers and C1:C2 is one array formula over them.
fn numbers_and_an_array() -> Workbook {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("array.xlsx");
    let mut source = rust_xlsxwriter::Workbook::new();
    let sheet = source.add_worksheet();
    sheet.write_number(0, 0, 1.0).unwrap();
    sheet.write_number(1, 0, 2.0).unwrap();
    sheet.write_array_formula(0, 2, 1, 2, "{=A1:A2*2}").unwrap();
    source.save(&path).unwrap();
    zenkai_engine::open_xlsx(&path).unwrap().workbook
}

#[gpui_kit::test]
fn delete_where_a_later_area_cuts_an_array_takes_the_earlier_area_back(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, numbers_and_an_array());
    let depth = undo_depth(&mut app);
    let array = app.input("C1");
    assert!(array.contains("A1:A2"), "the array is there: {array}");
    app.select_areas(&["A1:A2", "C2:C2"]);
    app.press("delete");
    assert_eq!(app.input("A1"), "1");
    assert_eq!(app.input("A2"), "2");
    assert_eq!(app.input("C1"), array);
    assert_eq!(undo_depth(&mut app), depth, "no undo step was left");
    assert!(!app.notice_texts().is_empty(), "the refusal is shown");
}

#[gpui_kit::test]
fn bold_applies_to_every_area_and_one_undo_takes_it_from_all(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, two_columns());
    app.select_areas(&["A1:A2", "C1:C2"]);
    app.dispatch(actions::ToggleBold);
    for cell in ["A1", "A2", "C1", "C2"] {
        assert!(is_bold(&mut app, cell), "{cell}");
    }
    assert!(!is_bold(&mut app, "E1"));
    assert_eq!(area_count(&mut app), 2, "the selection stays as it was");
    app.undo();
    for cell in ["A1", "A2", "C1", "C2"] {
        assert!(!is_bold(&mut app, cell), "{cell}");
    }
}

#[gpui_kit::test]
fn clear_formats_and_clear_all_reach_every_area(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, two_columns());
    app.select_areas(&["A1:A2", "C1:C2"]);
    app.dispatch(actions::ToggleBold);
    app.dispatch(actions::ClearFormats);
    assert!(!is_bold(&mut app, "A2"));
    assert!(!is_bold(&mut app, "C1"));
    assert_eq!(inputs(&mut app), ["1", "2", "3", "4", "5"]);
    app.dispatch(actions::ClearAll);
    assert_eq!(inputs(&mut app), ["", "", "", "", "5"]);
    app.undo();
    assert_eq!(inputs(&mut app), ["1", "2", "3", "4", "5"]);
}

#[gpui_kit::test]
fn auto_fit_column_width_reaches_every_area_in_one_undo_step(cx: &mut TestAppContext) {
    let mut book = two_columns();
    book.set_input(SHEET, at("C2"), "a long piece of text")
        .unwrap();
    let mut app = Harness::open(cx, book);
    let width_of_c = |app: &mut Harness<'_>| {
        app.with_workbook(|workbook, sheet| {
            let column = at("C1").col;
            workbook
                .sizes(sheet)
                .columns
                .iter()
                .find(|span| span.first <= column && column <= span.last)
                .map_or(DEFAULT_COL_WIDTH, |span| span.width)
        })
    };
    let before = width_of_c(&mut app);
    app.select_areas(&["A1:A2", "C1:C2"]);
    app.dispatch(actions::AutoFitColumnWidth);
    assert!(width_of_c(&mut app) > before, "column C was fitted");
    app.undo();
    assert_eq!(width_of_c(&mut app), before, "one undo takes it back");
}

#[gpui_kit::test]
fn a_command_that_refuses_several_areas_says_nothing_while_a_notes_tab_is_shown(
    cx: &mut TestAppContext,
) {
    let mut app = Harness::open(cx, two_columns());
    app.select_areas(&["A1:A2", "C1:C2"]);
    app.update(|workspace, _| workspace.documents.open_notes());
    let refused = app.update(|workspace, cx| workspace.refuse_several_areas(cx));
    assert!(!refused);
    assert!(app.notice_texts().is_empty());
}

fn assert_refused<A: Action>(cx: &mut TestAppContext, action: A) {
    assert_refused_with_clipboard(cx, action, None);
}

fn assert_refused_with_clipboard<A: Action>(
    cx: &mut TestAppContext,
    action: A,
    clipboard: Option<&str>,
) {
    let name = action.name();
    let mut app = Harness::open(cx, two_columns());
    if let Some(text) = clipboard {
        app.update(|_, cx| cx.write_to_clipboard(ClipboardItem::new_string(text.to_string())));
    }
    app.select_areas(&["A1:A2", "C1:C2"]);
    app.dispatch(action);
    assert!(
        app.notice_texts()
            .contains(&t!("notice.multiple_selections").to_string()),
        "{name} says it won't work on multiple selections"
    );
    assert_eq!(inputs(&mut app), ["1", "2", "3", "4", "5"], "{name}");
    assert_eq!(area_count(&mut app), 2, "{name} keeps the selection");
    assert!(
        app.update(|workspace, _| workspace.clipboard_source.is_none()),
        "{name} copies nothing"
    );
}

#[gpui_kit::test]
fn cut_is_refused_on_several_areas(cx: &mut TestAppContext) {
    assert_refused(cx, actions::Cut);
}

#[gpui_kit::test]
fn copy_is_refused_on_several_areas(cx: &mut TestAppContext) {
    assert_refused(cx, actions::Copy);
}

#[gpui_kit::test]
fn sort_is_refused_on_several_areas(cx: &mut TestAppContext) {
    assert_refused(cx, actions::SortAscending);
}

#[gpui_kit::test]
fn fill_down_is_refused_on_several_areas(cx: &mut TestAppContext) {
    assert_refused(cx, actions::FillDown);
}

#[gpui_kit::test]
fn inserting_rows_is_refused_on_several_areas(cx: &mut TestAppContext) {
    assert_refused(cx, actions::InsertRows);
}

#[gpui_kit::test]
fn remove_duplicates_is_refused_on_several_areas(cx: &mut TestAppContext) {
    assert_refused(cx, actions::RemoveDuplicates);
}

#[gpui_kit::test]
fn a_filter_is_refused_on_several_areas(cx: &mut TestAppContext) {
    assert_refused(cx, actions::ToggleAutoFilter);
}

#[gpui_kit::test]
fn text_to_columns_is_refused_on_several_areas(cx: &mut TestAppContext) {
    assert_refused(cx, actions::TextToColumns);
}

#[gpui_kit::test]
fn paste_is_refused_on_several_areas(cx: &mut TestAppContext) {
    assert_refused_with_clipboard(cx, actions::Paste, Some("9"));
}

#[gpui_kit::test]
fn paste_values_is_refused_on_several_areas(cx: &mut TestAppContext) {
    assert_refused_with_clipboard(cx, actions::PasteValues, Some("9"));
}

#[gpui_kit::test]
fn paste_special_is_refused_on_several_areas(cx: &mut TestAppContext) {
    assert_refused(cx, actions::PasteSpecial);
}

#[gpui_kit::test]
fn fill_series_is_refused_on_several_areas(cx: &mut TestAppContext) {
    assert_refused(cx, actions::FillSeries);
}

fn undo_depth(app: &mut Harness<'_>) -> usize {
    app.with_workbook(|workbook, _| workbook.undo_depth())
}

fn too_many_cells_notice() -> String {
    t!("notice.fill_too_many_cells").to_string()
}

fn too_many_styled_cells_notice() -> String {
    t!("notice.style_too_many_cells").to_string()
}

// Two areas of 1,500,000 cells, away from the cells the tests look at.
const HUGE_AREAS: [&str; 2] = ["A1:A2", "C1:E500000"];

#[gpui_kit::test]
fn a_style_command_over_areas_that_add_up_past_the_budget_writes_nothing(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, two_columns());
    let depth = undo_depth(&mut app);
    app.select_areas(&HUGE_AREAS);
    app.dispatch(actions::ToggleBold);
    assert!(app.notice_texts().contains(&too_many_styled_cells_notice()));
    assert_eq!(
        app.notice_severity(&too_many_styled_cells_notice()),
        Some(Severity::Warning)
    );
    assert!(!is_bold(&mut app, "A1"), "the first area was not written");
    assert_eq!(undo_depth(&mut app), depth, "no undo step was left");
}

#[gpui_kit::test]
fn each_area_under_the_budget_but_not_their_sum_is_refused_for_every_style_command(
    cx: &mut TestAppContext,
) {
    let mut app = Harness::open(cx, two_columns());
    let depth = undo_depth(&mut app);
    app.select_areas(&["A1:A600000", "C1:C600000"]);
    app.dispatch(actions::IncreaseDecimal);
    assert!(app.notice_texts().contains(&too_many_styled_cells_notice()));
    app.dispatch(actions::RotateCW);
    assert!(
        app.update(|workspace, _| workspace.rotation_job.is_none()),
        "the rotation job ended before anything is read"
    );
    app.dispatch(actions::ClearFormats);
    app.dispatch(actions::ClearAll);
    assert_eq!(undo_depth(&mut app), depth);
    assert_eq!(inputs(&mut app), ["1", "2", "3", "4", "5"]);
    let rotation = app.with_workbook(|workbook, _| workbook.cell(SHEET, at("A1")).style.rotation);
    assert_eq!(rotation, Rotation::Off);
}

#[gpui_kit::test]
fn ctrl_enter_over_areas_that_add_up_past_the_budget_writes_nothing(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, two_columns());
    let depth = undo_depth(&mut app);
    app.select_areas(&["A1:A600000", "C1:C600000"]);
    app.commit_to_selection("9");
    assert!(app.notice_texts().contains(&too_many_cells_notice()));
    assert_eq!(inputs(&mut app), ["1", "2", "3", "4", "5"]);
    assert_eq!(undo_depth(&mut app), depth);
}

fn open_format_cells_alignment(app: &mut Harness<'_>) {
    app.dispatch(actions::FormatCellsAlignment);
    assert!(app.update(|workspace, _| workspace.format_dialog.is_some()));
}

#[gpui_kit::test]
fn format_cells_ok_over_areas_that_add_up_past_the_budget_writes_nothing(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, two_columns());
    let depth = undo_depth(&mut app);
    app.select_areas(&HUGE_AREAS);
    open_format_cells_alignment(&mut app);
    app.update(|workspace, _| {
        if let Some(dialog) = workspace.format_dialog.as_mut() {
            dialog.align.draft.pick_horizontal(HAlign::Center);
        }
    });
    app.dispatch(actions::ApplyNumberFormat);
    assert!(app.notice_texts().contains(&too_many_styled_cells_notice()));
    assert_eq!(
        app.notice_severity(&too_many_styled_cells_notice()),
        Some(Severity::Warning)
    );
    let aligned = app.with_workbook(|workbook, _| workbook.cell(SHEET, at("A1")).style.align);
    assert_ne!(aligned, HAlign::Center, "the first area was not written");
    assert_eq!(undo_depth(&mut app), depth);
}

fn row_height(app: &mut Harness<'_>, a1: &str) -> Option<f32> {
    app.with_workbook(|workbook, sheet| {
        let row = at(a1).row;
        workbook
            .sizes(sheet)
            .rows
            .iter()
            .find(|(candidate, _)| *candidate == row)
            .map(|(_, height)| *height)
    })
}

#[gpui_kit::test]
fn format_cells_ok_with_wrap_over_two_areas_is_one_undo_step(cx: &mut TestAppContext) {
    let mut book = two_columns();
    let long = "word ".repeat(40);
    book.set_input(SHEET, at("A1"), &long).unwrap();
    book.set_input(SHEET, at("C3"), &long).unwrap();
    let mut app = Harness::open(cx, book);
    let depth = undo_depth(&mut app);
    app.select_areas(&["A1:A2", "C3:C4"]);
    open_format_cells_alignment(&mut app);
    app.update(|workspace, _| {
        if let Some(dialog) = workspace.format_dialog.as_mut() {
            dialog.align.draft.toggle_wrap();
        }
    });
    app.dispatch(actions::ApplyNumberFormat);
    let wraps = |app: &mut Harness<'_>, a1: &str| {
        app.with_workbook(|workbook, sheet| workbook.cell(sheet, at(a1)).style.wrap)
    };
    assert!(wraps(&mut app, "A2") && wraps(&mut app, "C4"));
    assert!(
        row_height(&mut app, "A1").is_some(),
        "the first area's row grew"
    );
    assert!(
        row_height(&mut app, "C3").is_some(),
        "the second area's row grew"
    );
    assert_eq!(
        undo_depth(&mut app),
        depth + 1,
        "the sizes are in the same step"
    );
    app.undo();
    assert!(!wraps(&mut app, "A2") && !wraps(&mut app, "C4"));
    assert_eq!(row_height(&mut app, "A1"), None);
    assert_eq!(row_height(&mut app, "C3"), None);
    assert_eq!(undo_depth(&mut app), depth);
}

#[gpui_kit::test]
fn ctrl_enter_fills_every_area_in_one_undo_step(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, two_columns());
    let depth = undo_depth(&mut app);
    app.select_areas(&["A1:A2", "C1:C2"]);
    app.commit_to_selection("9");
    assert_eq!(inputs(&mut app), ["9", "9", "9", "9", "5"]);
    assert_eq!(undo_depth(&mut app), depth + 1);
    app.undo();
    assert_eq!(inputs(&mut app), ["1", "2", "3", "4", "5"]);
}

// A formula of its own in every cell weighs far more than a byte for each.
fn assert_ctrl_enter_shares_one_formula(app: &mut Harness<'_>, areas: &[&str], cells: usize) {
    let history = |app: &mut Harness<'_>| {
        app.with_workbook(|workbook, _| (workbook.undo_depth(), workbook.undo_history_bytes()))
    };
    let (depth, bytes) = history(app);
    app.select_areas(areas);
    app.commit_to_selection("=$A1*2");
    let (depth_after, bytes_after) = history(app);
    assert_eq!(depth_after, depth + 1);
    let step = bytes_after - bytes;
    assert!(step < cells, "{step} bytes to undo {cells} cells");
}

#[gpui_kit::test]
fn ctrl_enter_with_a_formula_stores_it_once_for_the_whole_area(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, two_columns());
    assert_ctrl_enter_shares_one_formula(&mut app, &["G1:G3000"], 3000);
    assert_eq!(app.input("G2"), "=$A2*2");
    assert_eq!(app.input("G3000"), "=$A3000*2");
    let text = |app: &mut Harness<'_>, a1: &str| {
        app.with_workbook(|workbook, sheet| workbook.cell(sheet, at(a1)).text)
    };
    assert_eq!([text(&mut app, "G1"), text(&mut app, "G2")], ["2", "4"]);
    app.undo();
    assert_eq!([app.input("G1"), app.input("G3000")], ["", ""]);
}

#[gpui_kit::test]
fn ctrl_enter_with_a_formula_stores_it_once_for_each_of_several_areas(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, two_columns());
    let areas = ["G1:G3000", "I1:J1500"];
    assert_ctrl_enter_shares_one_formula(&mut app, &areas, 6000);
    let filled = ["G1", "G3000", "I1", "J1500"];
    assert_eq!(
        filled.map(|a1| app.input(a1)),
        ["=$A1*2", "=$A3000*2", "=$A1*2", "=$A1500*2"]
    );
    app.undo();
    assert_eq!(filled.map(|a1| app.input(a1)), ["", "", "", ""]);
    assert_eq!(inputs(&mut app), ["1", "2", "3", "4", "5"]);
    app.dispatch(actions::Redo);
    assert_eq!(app.input("J1500"), "=$A1500*2");
}

fn hidden_rows(app: &mut Harness<'_>) -> Vec<u32> {
    app.with_workbook(|workbook, sheet| {
        let mut rows: Vec<u32> = workbook
            .sizes(sheet)
            .rows
            .iter()
            .filter(|(_, height)| *height <= 0.0)
            .map(|(row, _)| row.get())
            .collect();
        rows.sort_unstable();
        rows
    })
}

#[gpui_kit::test]
fn hide_and_unhide_rows_reach_every_area_and_each_is_one_undo_step(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, two_columns());
    let depth = undo_depth(&mut app);
    app.select_areas(&["A1:A1", "C3:C3"]);
    app.dispatch(actions::HideRows);
    assert_eq!(hidden_rows(&mut app), [0, 2]);
    assert_eq!(undo_depth(&mut app), depth + 1);
    app.dispatch(actions::UnhideRows);
    assert_eq!(hidden_rows(&mut app), Vec::<u32>::new());
    assert_eq!(undo_depth(&mut app), depth + 2);
    app.undo();
    assert_eq!(hidden_rows(&mut app), [0, 2]);
    app.undo();
    assert_eq!(hidden_rows(&mut app), Vec::<u32>::new());
}

#[gpui_kit::test]
fn areas_that_together_cover_every_row_cannot_be_hidden(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, two_columns());
    let depth = undo_depth(&mut app);
    app.select_areas(&["A1:A524288", "B524289:B1048576"]);
    app.dispatch(actions::HideRows);
    assert!(
        app.notice_texts()
            .contains(&t!("notice.cannot_hide_everything").to_string())
    );
    assert_eq!(hidden_rows(&mut app), Vec::<u32>::new());
    assert_eq!(undo_depth(&mut app), depth);
}

#[gpui_kit::test]
fn stepping_decimals_reaches_every_area_in_one_undo_step(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, two_columns());
    let depth = undo_depth(&mut app);
    app.select_areas(&["A1:A2", "C1:C2"]);
    app.dispatch(actions::IncreaseDecimal);
    let formats = |app: &mut Harness<'_>| -> Vec<String> {
        app.with_workbook(|workbook, sheet| {
            ["A1", "A2", "C1", "C2", "E1"]
                .iter()
                .map(|cell| workbook.cell(sheet, at(cell)).style.num_fmt)
                .collect()
        })
    };
    let stepped = formats(&mut app);
    assert_ne!(stepped[0], "general");
    assert!(stepped[..4].iter().all(|code| *code == stepped[0]));
    assert_eq!(stepped[4], "general", "E1 is outside both areas");
    assert_eq!(undo_depth(&mut app), depth + 1);
    app.undo();
    assert!(formats(&mut app).iter().all(|code| code == "general"));
}

#[gpui_kit::test]
fn rotating_reaches_every_area_in_one_undo_step(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, two_columns());
    let depth = undo_depth(&mut app);
    app.select_areas(&["A1:A2", "C1:C2"]);
    app.dispatch(actions::RotateCW);
    let rotation = |app: &mut Harness<'_>, a1: &str| {
        app.with_workbook(|wb, sheet| wb.cell(sheet, at(a1)).style.rotation)
    };
    for cell in ["A1", "A2", "C1", "C2"] {
        assert_ne!(rotation(&mut app, cell), Rotation::Off, "{cell}");
    }
    assert_eq!(rotation(&mut app, "E1"), Rotation::Off);
    assert_eq!(undo_depth(&mut app), depth + 1);
    app.undo();
    assert_eq!(rotation(&mut app, "C2"), Rotation::Off);
}

fn font_of(app: &mut Harness<'_>, a1: &str) -> (String, Option<f32>) {
    app.with_workbook(|workbook, sheet| {
        let style = workbook.cell(sheet, at(a1)).style;
        (style.font_name, style.font_size)
    })
}

#[gpui_kit::test]
fn format_cells_sets_the_font_one_area_already_has_on_the_other_areas_too(cx: &mut TestAppContext) {
    let mut book = two_columns();
    for (cells, name, points) in [("A1:A2", "Arial", 14.0), ("C1:C2", "Calibri", 11.0)] {
        let area = zenkai_types::Range::parse_a1(cells).unwrap();
        book.apply_style(
            SHEET,
            area,
            StyleChange::FontName(FontName::new(name).unwrap()),
        )
        .unwrap();
        book.apply_style(
            SHEET,
            area,
            StyleChange::FontSize(FontSize::from_points(points).unwrap()),
        )
        .unwrap();
    }
    let mut app = Harness::open(cx, book);
    let depth = undo_depth(&mut app);
    app.select_areas(&["A1:A2", "C1:C2"]);
    app.dispatch(actions::FormatCellsFont);
    app.update(|workspace, _| {
        let dialog = workspace.format_dialog.as_ref().unwrap();
        assert!(
            dialog.font.draft.name_original.is_none(),
            "the name differs"
        );
        assert!(
            dialog.font.draft.size_original.is_none(),
            "the size differs"
        );
    });
    app.update_in_window(|workspace, window, cx| {
        let dialog = workspace.format_dialog.as_ref().unwrap();
        dialog
            .font
            .name
            .update(cx, |state, cx| state.set_value("Arial", window, cx));
        dialog
            .font
            .size
            .update(cx, |state, cx| state.set_value("14", window, cx));
    });
    app.dispatch(actions::ApplyNumberFormat);
    for cell in ["A1", "A2", "C1", "C2"] {
        assert_eq!(
            font_of(&mut app, cell),
            ("Arial".to_string(), Some(14.0)),
            "{cell}"
        );
    }
    assert_eq!(undo_depth(&mut app), depth + 1);
    app.undo();
    assert_eq!(font_of(&mut app, "C2"), ("Calibri".to_string(), Some(11.0)));
    assert_eq!(font_of(&mut app, "A1"), ("Arial".to_string(), Some(14.0)));
}

fn painter(app: &mut Harness<'_>) -> FormatPainter {
    app.update(|workspace, _| workspace.format_painter)
}

fn refused_several_areas(app: &mut Harness<'_>) -> bool {
    app.notice_texts()
        .contains(&t!("notice.multiple_selections").to_string())
}

#[gpui_kit::test]
fn the_format_painter_arms_only_from_one_area(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, two_columns());
    app.select_areas(&["A1:A2", "C1:C2"]);
    app.dispatch(actions::FormatPainter);
    assert_eq!(painter(&mut app), FormatPainter::Off);
    assert!(refused_several_areas(&mut app));
}

#[gpui_kit::test]
fn an_armed_format_painter_is_disarmed_whatever_the_selection(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, two_columns());
    app.select_areas(&["A1:A2"]);
    app.dispatch(actions::FormatPainter);
    assert!(matches!(painter(&mut app), FormatPainter::Armed(_)));
    app.select_areas(&["A1:A2", "C1:C2"]);
    app.dispatch(actions::FormatPainter);
    assert_eq!(painter(&mut app), FormatPainter::Off);
    assert!(!refused_several_areas(&mut app));
}

#[gpui_kit::test]
fn an_active_format_painter_is_locked_and_unlocked_whatever_the_selection(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, two_columns());
    app.select_areas(&["A1:A2"]);
    app.dispatch(actions::FormatPainter);
    app.select_areas(&["A1:A2", "C1:C2"]);
    app.dispatch(actions::LockFormatPainter);
    assert!(matches!(painter(&mut app), FormatPainter::Locked(_)));
    app.dispatch(actions::LockFormatPainter);
    assert_eq!(painter(&mut app), FormatPainter::Off);
    assert!(!refused_several_areas(&mut app));
}

use gpui_kit::{Action, TestAppContext};
use zenkai_engine::{Engine, Workbook};
use zenkai_types::{CellPos, Range, SheetId, ShownValues, StyleChange};

use super::harness::Harness;
use crate::actions;
use crate::documents::Documents;
use crate::filter::list_state::Outcome;

const FIRST: SheetId = SheetId(0);
const SECOND: SheetId = SheetId(1);

fn at(a1: &str) -> CellPos {
    CellPos::parse_a1(a1).unwrap()
}

fn two_sheets() -> Workbook {
    let mut book = Workbook::new_empty().unwrap();
    book.add_sheet().unwrap();
    for (sheet, values) in [(FIRST, ["3", "1", "2"]), (SECOND, ["30", "10", "20"])] {
        for (row, value) in values.into_iter().enumerate() {
            for column in ["A", "B"] {
                let cell = at(&format!("{column}{}", row + 1));
                book.set_input(sheet, cell, value).unwrap();
            }
        }
        let first = Range::parse_a1("A1:A1").unwrap();
        book.apply_style(sheet, first, StyleChange::Italic(true))
            .unwrap();
    }
    book
}

fn open_again(app: &mut Harness<'_>) {
    app.update_in(|workspace, window, cx| {
        workspace.documents = Documents::new(two_sheets());
        workspace.reset_grid(window, cx);
    });
    app.settle();
    app.select("A1:B3");
}

fn content(app: &mut Harness<'_>, sheet: SheetId) -> String {
    app.with_workbook(|book, _| {
        let cells: Vec<_> = (1..=8)
            .flat_map(|row| ["A", "B", "C"].map(|column| at(&format!("{column}{row}"))))
            .map(|cell| (book.input(sheet, cell), book.cell(sheet, cell).style))
            .collect();
        let rows: Vec<_> = (1..=4).map(|row| at(&format!("A{row}")).row).collect();
        format!(
            "{cells:?} {:?} {:?} {} {} {:?}",
            book.row_sizes(sheet, &rows),
            book.frozen(sheet),
            book.gridlines_shown(sheet),
            book.headings_shown(sheet),
            book.auto_filter(sheet).is_some(),
        )
    })
}

fn commands() -> Vec<Box<dyn Action>> {
    vec![
        Box::new(actions::ToggleBold),
        Box::new(actions::IncreaseDecimal),
        Box::new(actions::ClearFormats),
        Box::new(actions::ClearAll),
        Box::new(actions::FillDown),
        Box::new(actions::AutoSum),
        Box::new(actions::InsertDate),
        Box::new(actions::SortAscending),
        Box::new(actions::InsertRows),
        Box::new(actions::DeleteRows),
        Box::new(actions::InsertColumns),
        Box::new(actions::DeleteColumns),
        Box::new(actions::HideRows),
        Box::new(actions::FreezeTopRow),
        Box::new(actions::ToggleGridlines),
        Box::new(actions::ToggleHeadings),
        Box::new(actions::ToggleAutoFilter),
        Box::new(actions::RotateUp),
    ]
}

// Issue 969: the command wrote in the sheet that took the place of its own.
#[gpui_kit::test]
fn a_command_given_while_its_sheet_moves_writes_in_its_sheet(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, two_sheets());
    let mut astray = Vec::new();
    for command in commands() {
        let name = command.name();
        open_again(&mut app);
        let (before, other) = (content(&mut app, FIRST), content(&mut app, SECOND));
        app.dispatch_boxed(command.boxed_clone());
        let expected = content(&mut app, FIRST);
        assert_ne!(expected, before, "{name} changes nothing");

        open_again(&mut app);
        app.dispatch_unsettled(actions::MoveSheetRight);
        app.dispatch_boxed_unsettled(command);
        app.settle();
        if content(&mut app, SECOND) != expected || content(&mut app, FIRST) != other {
            astray.push(name);
        }
    }
    assert!(astray.is_empty(), "written elsewhere: {astray:?}");
}

fn enter(app: &mut Harness<'_>, sheet: SheetId, text: &str) {
    app.update_in(|workspace, window, cx| {
        workspace.commit_text(sheet, at("C1"), text.to_string(), window, cx);
    });
    app.settle();
}

fn c1(app: &mut Harness<'_>, sheet: SheetId) -> String {
    app.with_workbook(|book, _| book.input(sheet, at("C1")))
}

#[gpui_kit::test]
fn text_entered_while_its_sheet_moves_is_in_its_sheet(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, two_sheets());
    app.dispatch_unsettled(actions::MoveSheetRight);
    enter(&mut app, FIRST, "kept");
    assert_eq!(c1(&mut app, SECOND), "kept");
    assert_eq!(c1(&mut app, FIRST), "");
}

#[gpui_kit::test]
fn text_entered_while_a_move_is_undone_is_in_its_sheet(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, two_sheets());
    app.dispatch(actions::MoveSheetRight);
    app.dispatch_unsettled(actions::Undo);
    enter(&mut app, SECOND, "kept");
    assert_eq!(c1(&mut app, FIRST), "kept");
    assert_eq!(c1(&mut app, SECOND), "");
}

#[gpui_kit::test]
fn text_entered_while_a_sheet_before_is_deleted_is_in_its_sheet(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, two_sheets());
    app.update_in(|workspace, window, cx| {
        workspace.switch_sheet(SECOND, window, cx);
        workspace.edit(window, cx, |book| book.delete_sheet(FIRST));
    });
    enter(&mut app, SECOND, "kept");
    assert_eq!(app.input("A1"), "30");
    assert_eq!(c1(&mut app, FIRST), "kept");
}

fn delete_first(app: &mut Harness<'_>) {
    app.select("A1:B3");
    app.update_in(|workspace, window, cx| {
        workspace.edit(window, cx, |book| book.delete_sheet(FIRST));
    });
}

#[gpui_kit::test]
fn text_entered_while_its_sheet_is_deleted_is_in_no_other(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, two_sheets());
    let other = content(&mut app, SECOND);
    delete_first(&mut app);
    enter(&mut app, FIRST, "lost");
    assert_eq!(content(&mut app, FIRST), other);
    assert!(app.notice_texts().contains(&gone_notice()));
}

fn gone_notice() -> String {
    zenkai_i18n::t!("notice.edit_sheet_gone").to_string()
}

#[gpui_kit::test]
fn a_rotation_whose_sheet_is_deleted_ends_and_turns_no_other(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, two_sheets());
    let other = content(&mut app, SECOND);
    delete_first(&mut app);
    app.dispatch_unsettled(actions::RotateUp);
    app.settle();
    assert_eq!(content(&mut app, FIRST), other);
    assert!(!app.update(|workspace, _| workspace.rotation_is_running()));
    assert!(app.notice_texts().contains(&gone_notice()));
}

#[gpui_kit::test]
fn a_filter_whose_sheet_is_deleted_ends_and_filters_no_other(cx: &mut TestAppContext) {
    let mut book = two_sheets();
    for sheet in [FIRST, SECOND] {
        let list = Range::parse_a1("A1:B3").unwrap();
        book.toggle_auto_filter(sheet, list).unwrap();
    }
    let mut app = Harness::open(cx, book);
    let filter = |app: &mut Harness<'_>, sheet| {
        app.with_workbook(|book, _| format!("{:?}", book.auto_filter(sheet)))
    };
    let (other, unfiltered) = (content(&mut app, SECOND), filter(&mut app, SECOND));
    delete_first(&mut app);
    app.update_in(|workspace, window, cx| {
        let shown = Outcome::Set(ShownValues {
            values: vec!["2".to_string()],
            blanks: false,
        });
        workspace.apply_filter(FIRST, at("A1").col, shown, window, cx);
        assert!(workspace.filter_job.is_some());
    });
    app.settle();
    assert_eq!(content(&mut app, FIRST), other);
    assert_eq!(filter(&mut app, FIRST), unfiltered);
    assert!(app.update(|workspace, _| workspace.filter_job.is_none()));
    assert!(app.notice_texts().contains(&gone_notice()));
}

fn sheets_and_shown(app: &mut Harness<'_>) -> (Vec<String>, String) {
    app.update(|workspace, _| {
        let document = workspace.documents.active().unwrap();
        let names: Vec<_> = document
            .sheets
            .iter()
            .map(|sheet| sheet.name.clone())
            .collect();
        let shown = names[document.sheet.0 as usize].clone();
        (names, shown)
    })
}

#[gpui_kit::test]
fn the_copy_of_a_sheet_that_was_moving_is_shown(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, two_sheets());
    app.dispatch_unsettled(actions::MoveSheetRight);
    app.dispatch_unsettled(actions::DuplicateSheet);
    app.settle();
    let (names, shown) = sheets_and_shown(&mut app);
    assert_eq!(names[..2], ["Sheet2", "Sheet1"]);
    assert_eq!(shown, names[2]);
}

#[gpui_kit::test]
fn a_sheet_added_behind_another_change_is_shown(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, two_sheets());
    app.dispatch_unsettled(actions::DuplicateSheet);
    app.dispatch_unsettled(actions::NewSheet);
    app.settle();
    let (names, shown) = sheets_and_shown(&mut app);
    assert_eq!(names.len(), 4);
    assert_eq!(names[2], "Sheet2");
    assert_eq!(shown, names[3]);
}

#[gpui_kit::test]
fn the_sheet_in_the_place_of_a_deleted_one_that_was_moving_is_shown(cx: &mut TestAppContext) {
    let mut book = two_sheets();
    book.add_sheet().unwrap();
    let mut app = Harness::open(cx, book);
    app.dispatch_unsettled(actions::MoveSheetRight);
    app.update_in(|workspace, window, cx| {
        let asked = workspace.documents.active_id().unwrap();
        workspace.delete_confirmed_sheet(asked, "Sheet1".to_string(), window, cx);
    });
    app.settle();
    let (names, shown) = sheets_and_shown(&mut app);
    assert_eq!(names, ["Sheet2", "Sheet3"]);
    assert_eq!(shown, "Sheet3");
}

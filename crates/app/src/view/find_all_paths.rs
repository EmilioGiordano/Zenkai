use gpui_kit::{Focusable, TestAppContext};
use zenkai_engine::{Engine, Workbook};
use zenkai_types::{CellPos, SheetId};

use super::harness::Harness;
use crate::actions;
use crate::find::{FindCombo, MAX_MATCHES, Message, Tone};

const SHEET: SheetId = SheetId(0);

fn column(values: &[&str]) -> Workbook {
    let mut book = Workbook::new_empty().unwrap();
    let rows: Vec<Vec<String>> = values.iter().map(|value| vec![value.to_string()]).collect();
    book.set_inputs(SHEET, CellPos::default(), &rows).unwrap();
    book
}

fn find(app: &mut Harness<'_>, query: &str) {
    app.dispatch(actions::Find);
    app.type_text(query);
}

fn active(app: &mut Harness<'_>) -> String {
    app.update(|workspace, cx| workspace.grid.read(cx).selection().active.to_string())
}

fn active_sheet(app: &mut Harness<'_>) -> SheetId {
    app.update(|workspace, _| workspace.documents.active().unwrap().sheet)
}

// The cells listed, as sheet and address, and the row the list highlights.
fn listed(app: &mut Harness<'_>) -> Option<(Vec<(SheetId, String)>, usize)> {
    app.update(|workspace, _| {
        let results = workspace.find_bar()?.results.as_ref()?;
        let list = results.list.as_ref()?;
        let rows = list
            .rows
            .iter()
            .map(|row| (row.found.sheet, row.found.pos.to_string()))
            .collect();
        Some((rows, results.current))
    })
}

fn cells(rows: &[(SheetId, String)]) -> Vec<&str> {
    rows.iter().map(|(_, cell)| cell.as_str()).collect()
}

fn focus_list(app: &mut Harness<'_>) {
    app.update_in_window(|workspace, window, cx| {
        let list = workspace.find_bar().unwrap().focus.results.clone();
        window.focus(&list, cx);
    });
}

#[gpui_kit::test]
fn find_all_lists_every_match_on_the_sheet_and_selects_the_first(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, column(&["North", "South", "=1+2", "North lead"]));
    find(&mut app, "north");
    app.dispatch(actions::FindAll);
    let (rows, current) = listed(&mut app).expect("the list is open");
    assert_eq!(cells(&rows), ["A1", "A4"]);
    assert_eq!(current, 0);
    assert_eq!(active(&mut app), "A1");
    let line = app.update(|workspace, _| {
        workspace
            .find_bar()
            .unwrap()
            .results
            .as_ref()
            .unwrap()
            .count_line()
    });
    assert_eq!(line, (Tone::Info, "2 cells found".to_string()));
    let row = app.update(|workspace, _| {
        let list = workspace.find_bar().unwrap().results.as_ref().unwrap();
        list.list.as_ref().unwrap().rows[1].clone()
    });
    assert_eq!(row.value.as_ref(), "North lead");
    assert_eq!(row.formula, None);
}

#[gpui_kit::test]
fn find_all_over_the_workbook_lists_sheet_by_sheet(cx: &mut TestAppContext) {
    let mut book = column(&["North"]);
    let second = book.add_sheet().unwrap();
    book.set_input(second, CellPos::parse_a1("C3").unwrap(), "North")
        .unwrap();
    let mut app = Harness::open(cx, book);
    find(&mut app, "north");
    app.dispatch(actions::ToggleFindOptions);
    app.update_in_window(|workspace, window, cx| {
        workspace.pick_find_item(FindCombo::Within, 1, window, cx)
    });
    app.dispatch(actions::FindAll);
    let (rows, _) = listed(&mut app).expect("the list is open");
    assert_eq!(
        rows,
        [(SHEET, "A1".to_string()), (second, "C3".to_string())]
    );
    focus_list(&mut app);
    app.press("down");
    assert_eq!(active_sheet(&mut app), second);
    assert_eq!(active(&mut app), "C3");
    assert!(listed(&mut app).is_some(), "a sheet switch keeps the list");
}

#[gpui_kit::test]
fn enter_on_a_result_selects_its_cell_and_moves_to_the_grid(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, column(&["North", "North", "North"]));
    find(&mut app, "north");
    app.dispatch(actions::FindAll);
    focus_list(&mut app);
    app.press("end");
    assert_eq!(active(&mut app), "A3");
    app.press("up");
    app.press("enter");
    assert_eq!(active(&mut app), "A2");
    let grid = app.update(|workspace, cx| workspace.grid.focus_handle(cx));
    assert!(app.is_focused(&grid));
    assert_eq!(listed(&mut app).map(|(_, current)| current), Some(1));
}

#[gpui_kit::test]
fn find_next_moves_the_list_highlight_with_the_grid(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, column(&["North", "North", "North"]));
    find(&mut app, "north");
    app.dispatch(actions::FindAll);
    app.dispatch(actions::FindNext);
    assert_eq!(active(&mut app), "A2");
    assert_eq!(listed(&mut app).map(|(_, current)| current), Some(1));
}

#[gpui_kit::test]
fn a_cancelled_find_all_opens_no_list(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, column(&["North"]));
    find(&mut app, "north");
    app.dispatch_unsettled(actions::FindAll);
    app.dispatch_unsettled(actions::CloseFind);
    app.settle();
    assert!(listed(&mut app).is_none());
    let message = app.update(|workspace, _| workspace.find_bar().unwrap().message);
    assert_eq!(message, Message::SearchCancelled);
}

#[gpui_kit::test]
fn find_all_stops_at_the_cap_and_says_so(cx: &mut TestAppContext) {
    let rows = vec![vec!["a".to_string()]; MAX_MATCHES + 1];
    let mut book = Workbook::new_empty().unwrap();
    book.set_inputs(SHEET, CellPos::default(), &rows).unwrap();
    let mut app = Harness::open(cx, book);
    find(&mut app, "a");
    app.dispatch(actions::FindAll);
    let (rows, _) = listed(&mut app).expect("the list is open");
    assert_eq!(rows.len(), MAX_MATCHES);
    let line = app.update(|workspace, _| {
        workspace
            .find_bar()
            .unwrap()
            .results
            .as_ref()
            .unwrap()
            .count_line()
    });
    assert_eq!(
        line,
        (
            Tone::Warning,
            "100,000+ cells found (showing first 100,000)".to_string()
        )
    );
}

#[gpui_kit::test]
fn an_edit_closes_the_list(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, column(&["North", "North"]));
    find(&mut app, "north");
    app.dispatch(actions::FindAll);
    assert!(listed(&mut app).is_some());
    app.select("B1");
    app.commit_to_selection("edited");
    assert!(listed(&mut app).is_none());
}

#[gpui_kit::test]
fn an_option_change_closes_the_list(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, column(&["North", "North"]));
    find(&mut app, "north");
    app.dispatch(actions::FindAll);
    assert!(listed(&mut app).is_some());
    app.update_in_window(|workspace, _, cx| workspace.toggle_find_case(cx));
    assert!(listed(&mut app).is_none());
}

#[gpui_kit::test]
fn tab_reaches_find_all_and_the_list(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, column(&["North", "North"]));
    find(&mut app, "north");
    app.dispatch(actions::FindAll);
    let focus = app.update(|workspace, _| {
        let focus = &workspace.find_bar().unwrap().focus;
        (focus.find_all.clone(), focus.results.clone())
    });
    app.update_in_window(|workspace, window, cx| {
        let input = workspace.find_bar().unwrap().input.clone();
        input.update(cx, |state, cx| state.focus(window, cx));
    });
    app.press("tab");
    app.press("tab");
    assert!(app.is_focused(&focus.0));
    app.press("tab");
    app.press("tab");
    app.press("tab");
    assert!(app.is_focused(&focus.1));
    app.press("tab");
    let input = app.update(|workspace, cx| {
        workspace
            .find_bar()
            .unwrap()
            .input
            .read(cx)
            .focus_handle(cx)
    });
    assert!(app.is_focused(&input));
}

#[gpui_kit::test]
fn a_window_too_short_for_the_list_and_the_grid_hides_the_list(cx: &mut TestAppContext) {
    let values = vec!["North"; 20];
    let mut app = Harness::open(cx, column(&values));
    find(&mut app, "north");
    app.dispatch(actions::FindAll);
    let shown = |app: &mut Harness<'_>| app.drawn_bounds("find-results").is_some();
    app.resize_height(800.0);
    assert!(shown(&mut app));
    app.resize_height(300.0);
    assert!(!shown(&mut app), "the grid keeps its five rows");
    assert!(
        listed(&mut app).is_some(),
        "Find Next still has the matches"
    );
    app.resize_height(800.0);
    assert!(shown(&mut app));
}

// Sheet1 has North in A1 (inside the range name Block) and in B2 (named Total); Sheet2 has
// North in A1, named Local on Sheet2 only.
fn named_cells() -> Workbook {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("names.xlsx");
    let mut source = rust_xlsxwriter::Workbook::new();
    let first = source.add_worksheet().set_name("Sheet1").unwrap();
    first.write_string(0, 0, "North").unwrap();
    first.write_string(1, 1, "North").unwrap();
    let second = source.add_worksheet().set_name("Sheet2").unwrap();
    second.write_string(0, 0, "North").unwrap();
    source.define_name("Block", "=Sheet1!$A$1:$A$3").unwrap();
    source.define_name("Total", "=Sheet1!$B$2").unwrap();
    source.define_name("Sheet2!Local", "=Sheet2!$A$1").unwrap();
    source.save(&path).unwrap();
    zenkai_engine::open_xlsx(&path).unwrap().workbook
}

#[gpui_kit::test]
fn a_row_names_its_sheet_its_book_and_a_name_on_that_one_cell(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, named_cells());
    find(&mut app, "north");
    app.dispatch(actions::ToggleFindOptions);
    app.update_in_window(|workspace, window, cx| {
        workspace.pick_find_item(FindCombo::Within, 1, window, cx)
    });
    app.dispatch(actions::FindAll);
    let (book, rows, document) = app.update(|workspace, _| {
        let document = workspace.documents.active().unwrap().name();
        let list = workspace.find_bar().unwrap().results.as_ref().unwrap();
        let list = list.list.as_ref().unwrap();
        let rows: Vec<(String, String, Option<String>)> = list
            .rows
            .iter()
            .map(|row| {
                (
                    row.sheet.to_string(),
                    row.found.pos.to_string(),
                    row.name.as_ref().map(|name| name.to_string()),
                )
            })
            .collect();
        (list.book.to_string(), rows, document)
    });
    assert_eq!(book, document);
    assert!(!book.is_empty());
    assert_eq!(
        rows,
        [
            ("Sheet1".to_string(), "A1".to_string(), None),
            (
                "Sheet1".to_string(),
                "B2".to_string(),
                Some("Total".to_string())
            ),
            (
                "Sheet2".to_string(),
                "A1".to_string(),
                Some("Local".to_string())
            ),
        ]
    );
}

#[gpui_kit::test]
fn a_list_that_goes_away_with_the_focus_hands_it_to_find_what(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, column(&["North", "North"]));
    app.select("B1");
    app.commit_to_selection("edited");
    find(&mut app, "north");
    app.dispatch(actions::FindAll);
    focus_list(&mut app);
    app.press("down");
    app.undo();
    assert!(listed(&mut app).is_none());
    app.press("escape");
    assert!(app.update(|workspace, _| workspace.find_bar().is_none()));
}

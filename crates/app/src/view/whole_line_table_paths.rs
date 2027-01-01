use std::io::{Cursor, Read};
use std::path::{Path, PathBuf};

use gpui_kit::TestAppContext;
use rust_xlsxwriter::{Note, Table, TableColumn, Workbook as Source, Worksheet};
use zenkai_engine::{Engine, SaveTarget, Unsupported, open_xlsx, save_xlsx};
use zenkai_types::{CellPos, LineAxis, LineChange, Range, SheetId, StyleChange};

use super::harness::Harness;
use crate::actions;
use crate::documents::Documents;

const TABLE_PART: &str = "xl/tables/table1.xml";
const NOTE_PART: &str = "xl/comments1.xml";
const SHEET_PART: &str = "xl/worksheets/sheet1.xml";
const HEADERS: [&str; 3] = ["Name", "Qty", "Price"];
const OPENED: &str = "B4:D6";

#[derive(Clone, Copy, PartialEq)]
enum Beside {
    Nothing,
    Note,
}

// The table spans B4:D6 under HEADERS; with `Beside::Note`, G3 holds a note beside it, on
// no line the cases delete.
fn source(dir: &Path, beside: Beside) -> PathBuf {
    let path = dir.join("source.xlsx");
    let mut source = Source::new();
    let sheet = source.add_worksheet();
    for (col, header) in (1u16..).zip(HEADERS) {
        sheet.write_string(3, col, header).unwrap();
        for row in 4..=5u32 {
            sheet
                .write_number(row, col, f64::from(row * 10 + u32::from(col)))
                .unwrap();
        }
    }
    sheet.add_table(3, 1, 5, 3, &Table::new()).unwrap();
    if beside == Beside::Note {
        sheet.insert_note(2, 6, &Note::new("beside")).unwrap();
    }
    source.save(&path).unwrap();
    path
}

fn columns(name: &str) -> String {
    format!("{name}1:{name}1048576")
}

fn rows(number: u32) -> String {
    format!("A{number}:XFD{number}")
}

fn part(bytes: &[u8], name: &str) -> Option<String> {
    let mut archive = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
    let mut file = archive.by_name(name).ok()?;
    let mut text = String::new();
    file.read_to_string(&mut text).unwrap();
    Some(text)
}

// The values of `attribute` on every `element` start tag, in file order.
fn attributes(xml: &str, element: &str, attribute: &str) -> Vec<String> {
    let needle = format!(" {attribute}=\"");
    xml.split(&format!("<{element} "))
        .skip(1)
        .filter_map(|rest| {
            let tag = format!(" {}", &rest[..rest.find('>')?]);
            let value = &tag[tag.find(&needle)? + needle.len()..];
            Some(value[..value.find('"')?].to_string())
        })
        .collect()
}

struct Saved {
    dropped: Vec<Unsupported>,
    bytes: Vec<u8>,
}

fn save(app: &mut Harness<'_>, path: &Path, target: SaveTarget) -> Saved {
    let snapshot = app.with_workbook(|workbook, _| workbook.save_snapshot(path, target).unwrap());
    let dropped = snapshot.dropped().to_vec();
    save_xlsx(snapshot).unwrap();
    Saved {
        dropped,
        bytes: std::fs::read(path).unwrap(),
    }
}

// What a save writes for the table, checked against the header cells the model holds.
fn assert_table_at(app: &mut Harness<'_>, saved: &Saved, reference: &str) {
    let table = part(&saved.bytes, TABLE_PART).expect("the table is written");
    assert_eq!(attributes(&table, "table", "ref"), [reference], "{table}");
    assert_eq!(
        attributes(&table, "tableColumn", "name"),
        HEADERS,
        "{table}"
    );
    let header = reference.split(':').next().unwrap();
    assert_eq!(
        app.input(header),
        HEADERS[0],
        "the header row of {reference}"
    );
}

// Beside a table a moved note moves with its cell and the save writes both (#517).
fn assert_state(app: &mut Harness<'_>, dir: &Path, reference: &str, beside: Beside) {
    let name = format!("check-{}.xlsx", reference.replace(':', "-"));
    let saved = save(app, &dir.join(name), SaveTarget::Copy);
    assert_table_at(app, &saved, reference);
    assert_eq!(saved.dropped, []);
    let sheet = part(&saved.bytes, SHEET_PART).expect("the sheet is written");
    let kept = beside == Beside::Note;
    assert_eq!(sheet.contains("<legacyDrawing "), kept, "{sheet}");
    if kept {
        let note = part(&saved.bytes, NOTE_PART).expect("the note is written");
        assert!(note.contains("beside"), "{note}");
    }
}

fn edit_lines(app: &mut Harness<'_>, axis: LineAxis, change: LineChange) {
    match (axis, change) {
        (LineAxis::Row, LineChange::Insert) => app.dispatch(actions::InsertRows),
        (LineAxis::Row, LineChange::Delete) => app.dispatch(actions::DeleteRows),
        (LineAxis::Column, LineChange::Insert) => app.dispatch(actions::InsertColumns),
        (LineAxis::Column, LineChange::Delete) => app.dispatch(actions::DeleteColumns),
    }
}

// Runs go from the last to the first, so the run past the table moves first and leaves it
// as it was; only the run before it moves the table.
const CASES: [(LineAxis, LineChange, &str); 4] = [
    (LineAxis::Row, LineChange::Insert, "B5:D7"),
    (LineAxis::Row, LineChange::Delete, "B3:D5"),
    (LineAxis::Column, LineChange::Insert, "C4:E6"),
    (LineAxis::Column, LineChange::Delete, "A4:C6"),
];

fn undo_and_redo_each_case(cx: &mut TestAppContext, beside: Beside) {
    let dir = tempfile::tempdir().unwrap();
    let book = open_xlsx(&source(dir.path(), beside)).unwrap().workbook;
    let mut app = Harness::open(cx, book);
    assert_state(&mut app, dir.path(), OPENED, beside);
    for (axis, change, moved_to) in CASES {
        let areas = match axis {
            LineAxis::Row => [rows(2), rows(9)],
            LineAxis::Column => [columns("A"), columns("F")],
        };
        app.select_areas(&[&areas[0], &areas[1]]);
        edit_lines(&mut app, axis, change);
        assert_state(&mut app, dir.path(), moved_to, beside);
        app.undo();
        assert_state(&mut app, dir.path(), OPENED, beside);
        app.dispatch(actions::Redo);
        assert_state(&mut app, dir.path(), moved_to, beside);
        app.undo();
        assert_state(&mut app, dir.path(), OPENED, beside);
    }
}

#[gpui_kit::test]
fn undoing_several_whole_lines_around_a_table_puts_it_back_when_the_first_run_left_it(
    cx: &mut TestAppContext,
) {
    undo_and_redo_each_case(cx, Beside::Nothing);
}

#[gpui_kit::test]
fn undoing_several_whole_lines_around_a_table_and_a_note_puts_both_back(cx: &mut TestAppContext) {
    undo_and_redo_each_case(cx, Beside::Note);
}

fn reopen(app: &mut Harness<'_>, path: &Path) {
    let workbook = open_xlsx(path).unwrap().workbook;
    app.update_in_window(|workspace, window, cx| {
        workspace.documents = Documents::new(workbook);
        workspace.reset_grid(window, cx);
    });
}

#[gpui_kit::test]
fn several_whole_lines_around_a_table_survive_a_save_and_reopen_after_undo(
    cx: &mut TestAppContext,
) {
    let dir = tempfile::tempdir().unwrap();
    let book = open_xlsx(&source(dir.path(), Beside::Note))
        .unwrap()
        .workbook;
    let mut app = Harness::open(cx, book);
    app.select_areas(&[&rows(2), &rows(9)]);
    edit_lines(&mut app, LineAxis::Row, LineChange::Insert);
    let edited = dir.path().join("edited.xlsx");
    let saved = save(&mut app, &edited, SaveTarget::Document);
    assert_eq!(saved.dropped, []);
    assert_table_at(&mut app, &saved, "B5:D7");

    reopen(&mut app, &edited);
    assert_eq!(app.input("B5"), HEADERS[0]);
    app.select_areas(&[&rows(2), &rows(10)]);
    edit_lines(&mut app, LineAxis::Row, LineChange::Delete);
    assert_eq!(app.input("B4"), HEADERS[0]);
    app.undo();
    let undone = dir.path().join("undone.xlsx");
    let saved = save(&mut app, &undone, SaveTarget::Document);
    assert_eq!(saved.dropped, []);
    assert_table_at(&mut app, &saved, "B5:D7");

    reopen(&mut app, &undone);
    assert_eq!(app.input("C6"), "42");
    let again = save(
        &mut app,
        &dir.path().join("again.xlsx"),
        SaveTarget::Document,
    );
    assert_eq!(again.dropped, []);
    assert_table_at(&mut app, &again, "B5:D7");
}

const SPAN: &str = "=SUM(Sales[[Quantity]:[Price]])";

// The table Sales over A1:D3, its eight data cells holding 1, with SPAN typed in F1.
fn sales_with_a_span<'a>(
    cx: &'a mut TestAppContext,
    path: &Path,
    beside: impl FnOnce(&mut Worksheet),
) -> Harness<'a> {
    let mut source = Source::new();
    let sheet = source.add_worksheet();
    let headers = ["Quantity", "Tax", "Rate", "Price"];
    for (col, _) in (0u16..).zip(headers) {
        sheet.write_number(1, col, 1.0).unwrap();
        sheet.write_number(2, col, 1.0).unwrap();
    }
    let titled: Vec<_> = headers
        .iter()
        .map(|header| TableColumn::new().set_header(*header))
        .collect();
    let table = Table::new().set_name("Sales").set_columns(&titled);
    sheet.add_table(0, 0, 2, 3, &table).unwrap();
    beside(sheet);
    source.save(path).unwrap();

    let mut app = Harness::open(cx, open_xlsx(path).unwrap().workbook);
    app.select("F1");
    app.commit_to_selection(SPAN);
    assert_eq!(shown(&mut app, "F1"), "8");
    app
}

fn shown(app: &mut Harness<'_>, a1: &str) -> String {
    let at = CellPos::parse_a1(a1).unwrap();
    app.with_workbook(|workbook, sheet| workbook.cell(sheet, at).text)
}

// The run in the middle of the span goes first and the next one deletes a column the formula
// names.
#[gpui_kit::test]
fn deleting_the_middle_and_an_end_of_a_table_span_together_gives_ref(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let mut app = sales_with_a_span(cx, &dir.path().join("sales.xlsx"), |_| {});
    app.select_areas(&[&columns("A"), &columns("C")]);
    app.dispatch(actions::DeleteColumns);
    assert_eq!(shown(&mut app, "D1"), "#REF!");
    app.undo();
    assert_eq!(app.input("F1"), SPAN);
    assert_eq!(shown(&mut app, "F1"), "8");
    app.dispatch(actions::Redo);
    assert_eq!(shown(&mut app, "D1"), "#REF!");
}

#[gpui_kit::test]
fn a_header_deleted_or_typed_over_names_its_column(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("sales.xlsx");
    let mut app = sales_with_a_span(cx, &path, |_| {});
    let written = |app: &mut Harness<'_>| {
        let saved = save(app, &dir.path().join("check.xlsx"), SaveTarget::Copy);
        assert_eq!(saved.dropped, []);
        let table = part(&saved.bytes, TABLE_PART).expect("the table is written");
        attributes(&table, "tableColumn", "name")
    };
    app.select("A1");
    app.press("delete");
    let named = app.input("A1");
    assert!(
        ["Column1", "Columna1"].contains(&named.as_str()),
        "{named:?}"
    );
    assert_eq!(app.input("F1"), SPAN.replace("Quantity", &named));
    assert_eq!(shown(&mut app, "F1"), "8");
    assert_eq!(written(&mut app), [named.as_str(), "Tax", "Rate", "Price"]);
    app.undo();
    assert_eq!(app.input("F1"), SPAN);

    app.select("D1");
    app.type_text("Cost");
    app.press("enter");
    assert_eq!(app.input("F1"), SPAN.replace("Price", "Cost"));
    assert_eq!(shown(&mut app, "F1"), "8");
    assert_eq!(written(&mut app), ["Quantity", "Tax", "Rate", "Cost"]);
    app.undo();
    assert_eq!(app.input("F1"), SPAN);
    assert_eq!(written(&mut app), ["Quantity", "Tax", "Rate", "Price"]);
}

#[gpui_kit::test]
fn a_header_filled_over_the_next_one_names_its_column(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let mut app = sales_with_a_span(cx, &dir.path().join("sales.xlsx"), |_| {});
    app.select("C1:D1");
    app.press("ctrl-r");
    assert_eq!(app.input("D1"), "Rate2");
    assert_eq!(app.input("F1"), SPAN.replace("Price", "Rate2"));
    assert_eq!(shown(&mut app, "F1"), "8");
    app.undo();
    assert_eq!(app.input("F1"), SPAN);
    assert_eq!(app.input("D1"), "Price");
}

#[gpui_kit::test]
fn a_header_pasted_over_or_cleared_with_its_format_names_its_column(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let mut app = sales_with_a_span(cx, &dir.path().join("sales.xlsx"), |_| {});
    app.select("C1");
    app.press("ctrl-c");
    app.select("D1");
    app.press("ctrl-v");
    assert_eq!(app.input("D1"), "Rate2");
    assert_eq!(app.input("F1"), SPAN.replace("Price", "Rate2"));
    app.undo();
    assert_eq!(app.input("F1"), SPAN);

    app.select("D1");
    app.dispatch(actions::ClearAll);
    let named = app.input("D1");
    assert!(
        ["Column1", "Columna1"].contains(&named.as_str()),
        "{named:?}"
    );
    assert_eq!(app.input("F1"), SPAN.replace("Price", &named));
    assert_eq!(shown(&mut app, "F1"), "8");
    app.undo();
    assert_eq!(app.input("F1"), SPAN);
}

// Column C is deleted first and the array over A10:B10 then refuses the delete of column A.
#[gpui_kit::test]
fn a_refused_run_takes_back_the_table_columns_deleted_before_it(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let mut app = sales_with_a_span(cx, &dir.path().join("sales.xlsx"), |sheet| {
        sheet.write_array_formula(9, 0, 9, 1, "{=A2:B2*2}").unwrap();
    });
    let state = |app: &mut Harness<'_>| {
        ["A", "B", "C", "D", "E", "F"].map(|column| {
            ["1", "2", "3", "10"].map(|row| {
                let a1 = format!("{column}{row}");
                (app.input(&a1), shown(app, &a1))
            })
        })
    };
    let before = state(&mut app);
    let depth = app.with_workbook(|workbook, _| workbook.undo_depth());

    app.select_areas(&[&columns("C")]);
    app.dispatch(actions::DeleteColumns);
    assert_eq!(shown(&mut app, "E1"), "6", "column C alone can be deleted");
    app.undo();
    assert_eq!(state(&mut app), before);

    app.select_areas(&[&columns("A"), &columns("C")]);
    app.dispatch(actions::DeleteColumns);
    assert_eq!(state(&mut app), before);
    let after = app.with_workbook(|workbook, _| workbook.undo_depth());
    assert_eq!(after, depth);
    let saved = save(&mut app, &dir.path().join("copy.xlsx"), SaveTarget::Copy);
    let table = part(&saved.bytes, TABLE_PART).expect("the table is written");
    assert_eq!(attributes(&table, "table", "ref"), ["A1:D3"], "{table}");
    assert_eq!(saved.dropped, []);

    // The next undo is of the formula typed before the refused delete.
    app.undo();
    assert_eq!(app.input("F1"), "");
}

#[gpui_kit::test]
fn of_several_areas_only_the_one_under_the_header_takes_the_format_below(cx: &mut TestAppContext) {
    const SHEET: SheetId = SheetId(0);
    let dir = tempfile::tempdir().unwrap();
    let path = source(dir.path(), Beside::Nothing);
    let mut book = open_xlsx(&path).unwrap().workbook;
    let range = |text: &str| Range::parse_a1(text).unwrap();
    book.apply_style(SHEET, range("B4:D4"), StyleChange::Bold(true))
        .unwrap();
    book.set_number_format(SHEET, range("B5:D5"), "0.00")
        .unwrap();
    book.set_number_format(SHEET, range("B9"), "@").unwrap();
    book.set_number_format(SHEET, range("B10"), "0%").unwrap();
    let mut app = Harness::open(cx, book);
    let looks = |app: &mut Harness<'_>| {
        app.with_workbook(|workbook, sheet| {
            ["B4", "B5", "D5", "B6", "B10", "B11", "B12"].map(|cell| {
                let style = workbook.cell(sheet, CellPos::parse_a1(cell).unwrap()).style;
                (style.num_fmt, style.bold)
            })
        })
    };
    let depth = app.with_workbook(|workbook, _| workbook.undo_depth());
    let start = looks(&mut app);
    app.select_areas(&[&rows(5), &rows(10)]);
    app.dispatch(actions::InsertRows);
    let inserted = looks(&mut app);
    let expected = [
        ("general", true),
        ("0.00", false),
        ("0.00", false),
        ("0.00", false),
        ("@", false),
        ("@", false),
        ("0%", false),
    ];
    assert_eq!(
        inserted,
        expected.map(|(code, bold)| (code.to_string(), bold))
    );
    app.undo();
    assert_eq!(looks(&mut app), start);
    app.dispatch(actions::Redo);
    assert_eq!(looks(&mut app), inserted);
    assert_eq!(
        app.with_workbook(|workbook, _| workbook.undo_depth()),
        depth + 1
    );
}

// A save then writes the table with the new names and has nothing to warn about.
#[gpui_kit::test]
fn cells_cut_or_copied_onto_the_headers_name_their_columns(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let mut app = sales_with_a_span(cx, &dir.path().join("sales.xlsx"), |_| {});
    let written = |app: &mut Harness<'_>| {
        let saved = save(app, &dir.path().join("check.xlsx"), SaveTarget::Copy);
        assert_eq!(saved.dropped, []);
        let table = part(&saved.bytes, TABLE_PART).expect("the table is written");
        attributes(&table, "tableColumn", "name")
    };
    app.select("H1");
    app.commit_to_selection("One");
    app.select("H1");
    app.dispatch(actions::Cut);
    app.select("A1");
    app.dispatch(actions::Paste);
    assert_eq!(app.input("H1"), "");
    assert_eq!(app.input("F1"), SPAN.replace("Quantity", "One"));
    assert_eq!(written(&mut app), ["One", "Tax", "Rate", "Price"]);
    app.undo();
    assert_eq!(app.input("H1"), "One");
    assert_eq!(app.input("F1"), SPAN);

    for (cell, input) in [
        ("H5", "t"),
        ("I5", "t"),
        ("J5", "t"),
        ("K5", "t"),
        ("H6", "3"),
        ("H7", "0"),
    ] {
        app.select(cell);
        app.commit_to_selection(input);
    }
    app.select("H5:K7");
    app.dispatch(actions::Copy);
    app.select("A1");
    app.dispatch(actions::Paste);
    assert_eq!(app.input("F1"), "=SUM(Sales[[t]:[t4]])");
    assert_eq!(shown(&mut app, "F1"), "3");
    assert_eq!(written(&mut app), ["t", "t2", "t3", "t4"]);
    app.undo();
    assert_eq!(app.input("F1"), SPAN);
    assert_eq!(shown(&mut app, "F1"), "8");
    assert_eq!(written(&mut app), ["Quantity", "Tax", "Rate", "Price"]);
}

#[gpui_kit::test]
fn what_is_split_or_entered_over_the_headers_names_their_columns(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let mut app = sales_with_a_span(cx, &dir.path().join("sales.xlsx"), |_| {});
    let written = |app: &mut Harness<'_>| {
        let saved = save(app, &dir.path().join("check.xlsx"), SaveTarget::Copy);
        assert_eq!(saved.dropped, []);
        let table = part(&saved.bytes, TABLE_PART).expect("the table is written");
        attributes(&table, "tableColumn", "name")
    };
    app.select("C1:D1");
    app.commit_to_selection("=1+1");
    assert_eq!(app.input("F1"), SPAN.replace("Price", "02"));
    assert_eq!(written(&mut app), ["Quantity", "Tax", "0", "02"]);
    app.undo();
    assert_eq!(app.input("F1"), SPAN);

    app.select("D1");
    app.commit_to_selection("Net;Gross");
    app.select("D1");
    app.dispatch(actions::TextToColumns);
    app.dispatch(actions::TextToColumnsSemicolon);
    app.dispatch(actions::TextToColumnsFinish);
    assert_eq!(app.input("E1"), "Gross");
    assert_eq!(app.input("F1"), SPAN.replace("Price", "Net"));
    assert_eq!(written(&mut app), ["Quantity", "Tax", "Rate", "Net"]);
}

#[gpui_kit::test]
fn replace_all_over_a_header_names_its_column_in_one_undo_step(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let mut app = sales_with_a_span(cx, &dir.path().join("sales.xlsx"), |_| {});
    let depth = app.with_workbook(|workbook, _| workbook.undo_depth());
    app.dispatch(actions::Replace);
    app.type_text("Price");
    app.update_in_window(|workspace, window, cx| {
        let replace = workspace.find_bar().unwrap().replace.clone();
        replace.update(cx, |state, cx| state.set_value("Cost", window, cx));
    });
    app.dispatch(actions::ReplaceAllMatches);
    assert_eq!(app.input("D1"), "Cost");
    assert_eq!(app.input("F1"), SPAN.replace("Price", "Cost"));
    assert_eq!(shown(&mut app, "F1"), "8");
    assert_eq!(
        app.with_workbook(|workbook, _| workbook.undo_depth()),
        depth + 1
    );
    let saved = save(&mut app, &dir.path().join("check.xlsx"), SaveTarget::Copy);
    assert_eq!(saved.dropped, []);
    let table = part(&saved.bytes, TABLE_PART).expect("the table is written");
    assert_eq!(
        attributes(&table, "tableColumn", "name"),
        ["Quantity", "Tax", "Rate", "Cost"]
    );
    app.undo();
    assert_eq!(app.input("D1"), "Price");
    assert_eq!(app.input("F1"), SPAN);
}

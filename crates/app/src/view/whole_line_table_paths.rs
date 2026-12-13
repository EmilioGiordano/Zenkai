use std::io::{Cursor, Read};
use std::path::{Path, PathBuf};

use gpui_kit::TestAppContext;
use rust_xlsxwriter::{Note, Table, Workbook as Source};
use zenkai_engine::{SaveTarget, Unsupported, open_xlsx, save_xlsx};
use zenkai_types::{LineAxis, LineChange};

use super::harness::Harness;
use crate::actions;
use crate::documents::Documents;

const TABLE_PART: &str = "xl/tables/table1.xml";
const NOTE_PART: &str = "xl/comments1.xml";
const SHEET_PART: &str = "xl/worksheets/sheet1.xml";
const HEADERS: [&str; 3] = ["Name", "Qty", "Price"];
const OPENED: &str = "B4:D6";
// A save reports a dropped note's legacy drawing as images too.
const NOTE_DROPS: [Unsupported; 2] = [Unsupported::Images, Unsupported::Comments];

#[derive(Clone, Copy, PartialEq)]
enum Beside {
    Nothing,
    Note,
}

// The table spans B4:D6 under HEADERS; with `Beside::Note`, F2 holds a note beside it.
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
        sheet.insert_note(1, 5, &Note::new("beside")).unwrap();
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

// Beside a table a moved note is dropped and reported (#247); Undo brings it back.
fn assert_state(
    app: &mut Harness<'_>,
    dir: &Path,
    reference: &str,
    beside: Beside,
    dropped: &[Unsupported],
) {
    let name = format!("check-{}.xlsx", reference.replace(':', "-"));
    let saved = save(app, &dir.join(name), SaveTarget::Copy);
    assert_table_at(app, &saved, reference);
    assert_eq!(saved.dropped, dropped);
    let sheet = part(&saved.bytes, SHEET_PART).expect("the sheet is written");
    let kept = beside == Beside::Note && !dropped.contains(&Unsupported::Comments);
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
    let moved_drops: &[Unsupported] = match beside {
        Beside::Nothing => &[],
        Beside::Note => &NOTE_DROPS,
    };
    assert_state(&mut app, dir.path(), OPENED, beside, &[]);
    for (axis, change, moved_to) in CASES {
        let areas = match axis {
            LineAxis::Row => [rows(2), rows(9)],
            LineAxis::Column => [columns("A"), columns("F")],
        };
        app.select_areas(&[&areas[0], &areas[1]]);
        edit_lines(&mut app, axis, change);
        assert_state(&mut app, dir.path(), moved_to, beside, moved_drops);
        app.undo();
        assert_state(&mut app, dir.path(), OPENED, beside, &[]);
        app.dispatch(actions::Redo);
        assert_state(&mut app, dir.path(), moved_to, beside, moved_drops);
        app.undo();
        assert_state(&mut app, dir.path(), OPENED, beside, &[]);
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
    assert_eq!(saved.dropped, NOTE_DROPS);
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

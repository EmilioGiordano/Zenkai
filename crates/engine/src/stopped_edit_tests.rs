// An edit that stops the engine part way leaves no trace: the workbook is the one that never had
// it, and everything after it works.

use std::cell::Cell;
use std::fmt::Debug;
use std::path::Path;
use std::rc::Rc;

use ironcalc::base::forced_stops::{Point, stop_nowhere, stop_when};
use proptest::prelude::*;
use zenkai_types::{CellPos, ColIdx, DefinedName, Range, RowIdx, SheetId};

use crate::conditional_format::{HighlightRule, Preset};
use crate::error::EngineError;
use crate::file::open_xlsx;
use crate::model::FormatEdits;
use crate::notes_test_fixture::{Fixture, write_fixture};
use crate::save::{SaveTarget, save_xlsx};
use crate::sort_properties::state::{SheetState, first_difference};
use crate::workbook::{Engine, Workbook};

const SHEET: SheetId = SheetId(0);
const SECOND: SheetId = SheetId(1);

type Command = fn(&mut Workbook) -> Result<(), EngineError>;

fn at(a1: &str) -> CellPos {
    CellPos::parse_a1(a1).unwrap()
}

fn range(a1: &str) -> Range {
    Range::parse_a1(a1).unwrap()
}

fn rows(rows: &[&[&str]]) -> Vec<Vec<String>> {
    rows.iter()
        .map(|row| row.iter().map(|text| (*text).to_string()).collect())
        .collect()
}

// Numbers, chains of formulas, arrays, a rule, a name and two sheets that read each other, with
// steps to undo and to redo.
fn book() -> Workbook {
    let mut book = Workbook::new_empty().unwrap();
    let cells = rows(&[
        &["4", "=A1*2", "=B1+A2", "x"],
        &["3", "=A2*2", "=B2+A3", "y"],
        &["2", "=A3*2", "=B3+A4", "z"],
        &["1", "=A4*2", "=SUM(A1:B4)", "w"],
    ]);
    book.set_inputs(SHEET, at("A1"), &cells).unwrap();
    book.set_input(SHEET, at("F1"), "=A1:A4*10").unwrap();
    book.add_highlight_rule(
        SHEET,
        &[range("B1:B4")],
        &HighlightRule::GreaterThan("$A$1".to_string()),
        Preset::ALL[0],
        || false,
    )
    .unwrap();
    book.add_sheet().unwrap();
    book.set_input(SECOND, at("A1"), "=Sheet1!C4+1").unwrap();
    book.set_input(SHEET, at("D6"), "=Sheet2!A1*2").unwrap();
    book.model
        .new_defined_name("Total", None, "Sheet1!$C$4")
        .unwrap();
    book.set_input(SHEET, at("D7"), "=Total+1").unwrap();
    book.set_row_height(SHEET, RowIdx::default(), 50.0).unwrap();
    for text in ["1", "2", "3"] {
        book.set_input(SHEET, at("H9"), text).unwrap();
    }
    book.undo().unwrap();
    book.undo().unwrap();
    book
}

#[derive(Debug, PartialEq)]
struct Around {
    names: Vec<DefinedName>,
    depth: usize,
    dropped: usize,
    can_undo: bool,
    can_redo: bool,
    edits: FormatEdits,
}

fn around(book: &Workbook) -> Around {
    Around {
        names: book.defined_names(),
        depth: book.undo_depth(),
        dropped: book.dropped_undo_steps(),
        can_undo: book.can_undo(),
        can_redo: book.can_redo(),
        edits: book.format_edits(),
    }
}

fn assert_same_cells(one: &Workbook, two: &Workbook, when: &str) {
    let difference = first_difference(&SheetState::of_all(one), &SheetState::of_all(two));
    assert_eq!(difference, None, "{when}");
}

fn assert_same(one: &Workbook, two: &Workbook, when: &str) {
    assert_same_cells(one, two, when);
    assert_eq!(around(one), around(two), "{when}");
}

// Every step of both histories gives the same workbook.
fn assert_same_history(one: &mut Workbook, two: &mut Workbook, when: &str) {
    assert_same(one, two, when);
    let mut undone = 0;
    while two.can_undo() {
        one.undo().unwrap();
        two.undo().unwrap();
        undone += 1;
        assert_same_cells(one, two, &format!("{when}, {undone} undone"));
    }
    assert!(!one.can_undo(), "{when}");
    while two.can_redo() {
        one.redo().unwrap();
        two.redo().unwrap();
        assert_same_cells(one, two, &format!("{when}, redone"));
    }
    assert!(!one.can_redo(), "{when}");
}

fn is_evaluation(point: Point) -> bool {
    matches!(point, Point::Formula(_) | Point::Evaluated)
}

// Stops once, at the evaluation point after `passed` of them. Gives whether it did.
fn stop_after(passed: usize, counts: fn(Point) -> bool) -> Rc<Cell<bool>> {
    let stopped = Rc::new(Cell::new(false));
    let asked = Rc::clone(&stopped);
    let mut left = passed;
    stop_when(move |point| {
        if asked.get() || !counts(point) {
            return false;
        }
        if left > 0 {
            left -= 1;
            return false;
        }
        asked.set(true);
        true
    });
    stopped
}

fn stop_on(cell: CellPos) {
    let (row, column) = (
        i32::try_from(cell.row.get()).unwrap() + 1,
        i32::from(cell.col.get()) + 1,
    );
    stop_when(move |point| match point {
        Point::Formula(cell) => (cell.sheet, cell.row, cell.column) == (0, row, column),
        _ => false,
    });
}

fn refused<T: Debug>(result: Result<T, EngineError>) {
    result.unwrap_err();
}

fn saved_as(book: &Workbook, path: &Path, target: SaveTarget) -> Workbook {
    save_xlsx(book.save_snapshot(path, target).unwrap()).unwrap();
    open_xlsx(path).unwrap().workbook
}

fn assert_saves(book: &Workbook, like: &Workbook) {
    let dir = tempfile::tempdir().unwrap();
    for (name, target) in [
        ("copy", SaveTarget::Copy),
        ("document", SaveTarget::Document),
    ] {
        let saved = saved_as(book, &dir.path().join(format!("{name}.xlsx")), target);
        let expected = saved_as(like, &dir.path().join(format!("{name} like.xlsx")), target);
        assert_same_cells(&saved, &expected, "saved and opened again");
        for sheet in book.sheets() {
            for pos in book.filled_cells(sheet.id) {
                let text = |book: &Workbook| book.cell(sheet.id, pos).text;
                assert_eq!(text(&saved), text(book), "{pos}");
            }
        }
    }
}

#[test]
fn typing_is_taken_back_and_everything_after_it_works() {
    let (mut stopped, mut never) = (book(), book());
    stop_on(at("E1"));
    refused(stopped.run_edit(|book| book.set_input(SHEET, at("E1"), "=C1+C4")));
    assert_same(&stopped, &never, "after the edit");
    assert_saves(&stopped, &never);

    for book in [&mut stopped, &mut never] {
        book.run_edit(|book| book.set_input(SHEET, at("A1"), "40"))
            .unwrap();
        book.run_edit(|book| book.undo()).unwrap();
        book.run_edit(|book| book.redo()).unwrap();
        book.run_edit(|book| book.set_input(SHEET, at("E2"), "=A1+1"))
            .unwrap();
    }
    assert_eq!(stopped.cell(SHEET, at("B1")).text, "80");
    assert_same(&stopped, &never, "after the edits that followed");
    assert_saves(&stopped, &never);
    assert_same_history(&mut stopped, &mut never, "typing");
    stop_nowhere();
}

#[test]
fn several_in_a_row_leave_nothing() {
    let (mut stopped, mut never) = (book(), book());
    for passed in 0..12 {
        stop_after(passed % 4, is_evaluation);
        refused(stopped.run_edit(|book| book.set_input(SHEET, at("A2"), "77")));
        assert_same(&stopped, &never, "after one more");
    }
    stop_nowhere();
    assert_same_history(&mut stopped, &mut never, "several");
}

fn many_rows() -> Vec<Vec<String>> {
    (1..=60)
        .map(|row| vec![format!("{row}"), format!("=A{}*2", row + 10), "t".into()])
        .collect()
}

#[test]
fn a_paste_over_many_cells_is_taken_back() {
    let (mut stopped, mut never) = (book(), book());
    for passed in [0, 1, 30, 59, 60] {
        let stop = stop_after(passed, is_evaluation);
        refused(stopped.run_edit(|book| book.set_inputs(SHEET, at("A11"), &many_rows())));
        assert!(stop.get());
        assert_same(&stopped, &never, "after the paste");
    }
    stop_nowhere();
    for book in [&mut stopped, &mut never] {
        book.run_edit(|book| book.set_inputs(SHEET, at("A11"), &many_rows()))
            .unwrap();
    }
    assert_same_history(&mut stopped, &mut never, "the paste made after all");
}

// What each command writes is recorded before the next one, so those before it are taken back.
#[test]
fn a_stop_while_the_cells_are_written_is_taken_back() {
    let inputs: fn(Point) -> bool = |point| matches!(point, Point::Input(_));
    let (mut stopped, mut never) = (book(), book());
    let mut stops = 0;
    for passed in [0, 1, 7, 100] {
        let stop = stop_after(passed, inputs);
        refused(stopped.run_edit(|book| book.set_inputs(SHEET, at("A1"), &many_rows())));
        stops += usize::from(stop.get());
        assert_same(&stopped, &never, "after the paste");
    }
    assert_eq!(stops, 4);
    stop_after(0, inputs);
    refused(stopped.run_edit(|book| book.set_input(SHEET, at("F1"), "1")));
    stop_nowhere();
    assert_same_history(&mut stopped, &mut never, "typed over an array");
}

const COMMANDS: [(&str, Command); 22] = [
    ("type", |book| book.set_input(SHEET, at("A1"), "9")),
    ("type an array", |book| {
        book.set_input(SHEET, at("F1"), "=A1:B3*10")
    }),
    ("fill", |book| book.fill(SHEET, range("B1:C4"), true)),
    ("clear", |book| book.clear(SHEET, range("A1:B2"))),
    ("clear all", |book| book.clear_all(SHEET, range("A1:F2"))),
    ("sort", |book| {
        book.sort(SHEET, range("A1:B4"), at("A1").col, false)
    }),
    ("copy and paste", |book| {
        let copied = book.copy(SHEET, range("A1:C4"))?;
        book.paste(SHEET, at("A3"), &copied, false)
    }),
    ("cut and paste", |book| {
        let copied = book.copy(SHEET, range("A1:B2"))?;
        book.paste(SHEET, at("H1"), &copied, true)
    }),
    ("insert rows", |book| {
        book.insert_rows(SHEET, at("A2").row, 2)
    }),
    ("delete rows", |book| {
        book.delete_rows(SHEET, at("A2").row, 1)
    }),
    ("insert columns", |book| {
        book.insert_columns(SHEET, at("B1").col, 1)
    }),
    ("delete columns", |book| {
        book.delete_columns(SHEET, at("A1").col, 1)
    }),
    ("hide rows", |book| {
        book.set_rows_hidden(SHEET, range("A1:A2"), true)
    }),
    ("add a sheet", |book| book.add_sheet().map(|_| ())),
    ("duplicate a sheet", |book| book.duplicate_sheet(SHEET)),
    ("rename a sheet", |book| book.rename_sheet(SHEET, "Renamed")),
    ("delete a sheet", |book| book.delete_sheet(SHEET)),
    ("move a sheet", |book| book.move_sheet(SHEET, 1)),
    ("several as one step", |book| {
        book.as_one_undo_step(|book| {
            book.set_input(SHEET, at("A1"), "5")?;
            book.insert_rows(SHEET, at("A1").row, 1)?;
            book.set_input(SHEET, at("A3"), "6")
        })
    }),
    ("several steps", |book| {
        book.set_input(SHEET, at("A1"), "5")?;
        book.undo()?;
        book.undo()?;
        book.set_input(SHEET, at("A3"), "6")
    }),
    ("undo", |book| book.undo()),
    ("redo", |book| book.redo()),
];

#[test]
fn every_command_is_taken_back_wherever_it_stops() {
    for (name, command) in COMMANDS {
        let (mut stopped, mut never) = (book(), book());
        let mut moments = 0;
        loop {
            let stop = stop_after(moments, is_evaluation);
            let ran = stopped.run_edit(command);
            stop_nowhere();
            if !stop.get() {
                ran.unwrap();
                break;
            }
            refused(ran);
            let when = format!("{name}, stopped at {moments}");
            assert_same(&stopped, &never, &when);
            moments += 1;
        }
        never.run_edit(command).unwrap();
        assert_same_history(&mut stopped, &mut never, name);
    }
}

#[test]
fn undoing_and_redoing_rows_and_sheets_is_taken_back() {
    let made: [Command; 4] = [
        |book| book.delete_rows(SHEET, at("A2").row, 2),
        |book| book.insert_columns(SHEET, at("B1").col, 1),
        |book| book.delete_sheet(SHEET),
        |book| book.add_sheet().map(|_| ()),
    ];
    for (index, made) in made.into_iter().enumerate() {
        let (mut stopped, mut never) = (book(), book());
        for book in [&mut stopped, &mut never] {
            book.run_edit(made).unwrap();
        }
        let steps: [Command; 2] = [|book| book.undo(), |book| book.redo()];
        for step in steps {
            for moment in 0..40 {
                let stop = stop_after(moment, is_evaluation);
                let ran = stopped.run_edit(step);
                stop_nowhere();
                if !stop.get() {
                    ran.unwrap();
                    break;
                }
                refused(ran);
                let when = format!("command {index}, stopped at {moment}");
                assert_same(&stopped, &never, &when);
            }
            never.run_edit(step).unwrap();
            assert_same(&stopped, &never, &format!("command {index}"));
        }
    }
}

#[test]
fn notes_and_ignored_errors_come_back_with_their_rows() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("notes.xlsx");
    let comments = concat!(
        r#"<comments xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">"#,
        r#"<authors><author>Ann</author></authors><commentList>"#,
        r#"<comment ref="B3" authorId="0"><text><t>kept</t></text></comment>"#,
        r#"</commentList></comments>"#,
    );
    write_fixture(
        &path,
        &Fixture {
            second_sheet: true,
            with_text_numbers: true,
            comments,
            vml_cells: &["B3"],
            ..Fixture::default()
        },
    );
    let open = || {
        let mut book = open_xlsx(&path).unwrap().workbook;
        book.set_input(SHEET, at("H1"), "=A1&B3").unwrap();
        let cells = book.filled_cells(SHEET);
        book.ignore_number_text(SHEET, &cells, true).unwrap();
        book
    };
    let (mut stopped, mut never) = (open(), open());
    let commands: [Command; 4] = [
        |book| book.delete_rows(SHEET, at("A2").row, 2),
        |book| book.set_inputs(SHEET, at("A1"), &rows(&[&["1", "2"], &["3", "4"]])),
        |book| book.delete_sheet(SHEET),
        |book| {
            book.set_note_text(SHEET, at("B3"), "other")?;
            book.set_input(SHEET, at("A1"), "9")
        },
    ];
    for command in commands {
        stop_after(0, is_evaluation);
        refused(stopped.run_edit(command));
        stop_nowhere();
        assert_same(&stopped, &never, "after the edit");
        assert_eq!(
            stopped.cell_notes(SHEET).unwrap(),
            never.cell_notes(SHEET).unwrap()
        );
    }
    assert_same_history(&mut stopped, &mut never, "notes");
}

#[test]
fn the_steps_it_dropped_come_back() {
    let (mut stopped, mut never) = (book(), book());
    for book in [&mut stopped, &mut never] {
        book.limit_undo_history(book.undo_history_bytes());
    }
    stop_after(0, is_evaluation);
    refused(stopped.run_edit(|book| book.set_inputs(SHEET, at("A1"), &many_rows())));
    stop_nowhere();
    assert_same_history(&mut stopped, &mut never, "with a full history");
}

#[test]
fn a_workbook_sleeps_and_wakes_after_it() {
    let (mut stopped, mut never) = (book(), book());
    stop_after(1, is_evaluation);
    refused(stopped.run_edit(|book| book.insert_rows(SHEET, at("A2").row, 1)));
    stop_nowhere();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("sleeping");
    let kept = stopped.hibernate(&path).unwrap();
    let mut woken = Workbook::wake(&path, &kept).unwrap();
    assert_same_cells(&woken, &never, "awake");
    assert_same_cells(&stopped, &never, "the one that slept");
    woken.undo().unwrap();
    never.undo().unwrap();
    assert_same_cells(&woken, &never, "awake and undone");
}

// It stops for another reason than the edit, so refusing edits would refuse every one.
#[test]
fn a_formula_that_always_stops_shows_an_error_and_keeps_nothing_else_from_working() {
    let mut book = book();
    stop_on(at("B1"));
    refused(book.run_edit(|book| book.set_input(SHEET, at("A1"), "5")));
    assert_eq!(book.input(SHEET, at("A1")), "4");
    assert_eq!(book.cell(SHEET, at("B1")).text, "#ERROR!");
    assert_eq!(book.cell(SHEET, at("B2")).text, "6");

    book.run_edit(|book| book.set_input(SHEET, at("A1"), "5"))
        .unwrap();
    book.run_edit(|book| book.set_input(SHEET, at("A2"), "7"))
        .unwrap();
    assert_eq!(book.cell(SHEET, at("B2")).text, "14");
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("saved.xlsx");
    save_xlsx(book.save_snapshot(&path, SaveTarget::Document).unwrap()).unwrap();

    stop_nowhere();
    let opened = open_xlsx(&path).unwrap().workbook;
    assert_eq!(opened.input(SHEET, at("B1")), "=A1*2");
    assert_eq!(opened.cell(SHEET, at("B1")).text, "10");

    book.run_edit(|book| book.delete_rows(SHEET, at("A4").row, 1))
        .unwrap();
    assert_eq!(book.cell(SHEET, at("B1")).text, "10");
    // Once no formula stops, an edit that does is taken back again.
    stop_on(at("E1"));
    refused(book.run_edit(|book| book.set_input(SHEET, at("E1"), "=A1")));
    stop_nowhere();
    assert_eq!(book.input(SHEET, at("E1")), "");
}

// What moved is not recorded yet, so it may not come back whole, but the workbook still works.
#[test]
fn a_stop_while_rows_move_leaves_a_workbook_that_saves() {
    let mut book = book();
    let depth = book.undo_depth();
    stop_after(0, |point| point == Point::LinesMoved);
    refused(book.run_edit(|book| book.insert_rows(SHEET, at("A2").row, 1)));
    stop_nowhere();
    assert_eq!(book.undo_depth(), depth);
    book.run_edit(|book| book.set_input(SHEET, at("A1"), "30"))
        .unwrap();
    assert_eq!(book.cell(SHEET, at("B1")).text, "60");
    let dir = tempfile::tempdir().unwrap();
    saved_as(&book, &dir.path().join("a.xlsx"), SaveTarget::Document);
}

#[derive(Clone, Debug)]
enum Op {
    Type(u8, u8, String),
    Block(u8, u8, Vec<Vec<String>>),
    Fill(u8, u8, u8, u8, bool),
    Clear(u8, u8, u8, u8),
    Sort(u8, u8, u8, u8, bool),
    Paste(u8, u8, u8, u8, bool),
    Lines(bool, bool, u8, u8),
    Hide(u8, bool),
    Height(u8, u8),
    AddSheet,
    Duplicate,
    DeleteLast,
    Undo,
    Redo,
}

fn pos(row: u8, col: u8) -> CellPos {
    CellPos::new(
        RowIdx::clamped(i64::from(row)),
        ColIdx::clamped(i64::from(col)),
    )
}

fn area(a: u8, b: u8, c: u8, d: u8) -> Range {
    Range::new(pos(a.min(c), b.min(d)), pos(a.max(c), b.max(d)))
}

impl Op {
    fn run(&self, book: &mut Workbook) -> Result<(), EngineError> {
        match self {
            Op::Type(row, col, text) => book.set_input(SHEET, pos(*row, *col), text),
            Op::Block(row, col, rows) => book.set_inputs(SHEET, pos(*row, *col), rows),
            Op::Fill(a, b, c, d, down) => book.fill(SHEET, area(*a, *b, *c, *d), *down),
            Op::Clear(a, b, c, d) => book.clear(SHEET, area(*a, *b, *c, *d)),
            Op::Sort(a, b, c, d, descending) => {
                let range = area(*a, *b, *c, *d);
                book.sort(SHEET, range, range.start.col, *descending)
            }
            Op::Paste(a, b, c, d, cut) => {
                let copied = book.copy(SHEET, area(*a, *b, *c, *d))?;
                book.paste(SHEET, pos(*d, *a), &copied, *cut)
            }
            Op::Lines(true, true, line, count) => {
                book.insert_rows(SHEET, pos(*line, 0).row, u32::from(*count))
            }
            Op::Lines(true, false, line, count) => {
                book.delete_rows(SHEET, pos(*line, 0).row, u32::from(*count))
            }
            Op::Lines(false, true, line, count) => {
                book.insert_columns(SHEET, pos(0, *line).col, u16::from(*count))
            }
            Op::Lines(false, false, line, count) => {
                book.delete_columns(SHEET, pos(0, *line).col, u16::from(*count))
            }
            Op::Hide(row, hidden) => book.set_rows_hidden(SHEET, area(*row, 0, *row, 0), *hidden),
            Op::Height(row, pixels) => {
                book.set_row_height(SHEET, pos(*row, 0).row, f32::from(*pixels) + 20.0)
            }
            Op::AddSheet => book.add_sheet().map(|_| ()),
            Op::Duplicate => book.duplicate_sheet(SHEET),
            Op::DeleteLast => {
                let last = book.sheets().last().map_or(SHEET, |sheet| sheet.id);
                book.delete_sheet(last)
            }
            Op::Undo => book.undo(),
            Op::Redo => book.redo(),
        }
    }
}

fn text() -> impl Strategy<Value = String> {
    prop_oneof![
        3 => (-20i32..20).prop_map(|number| number.to_string()),
        1 => Just(String::new()),
        1 => Just("text".to_string()),
        6 => prop::sample::select(vec![
            "=A1+1",
            "=SUM(A1:C4)",
            "=B2*A3",
            "=A1:B2*2",
            "=SEQUENCE(3)",
            "=COUNTIF(A1:C6,\">2\")",
            "=Sheet2!A1+C3",
            "=Total*2",
            "=IF(A2>3,B3,C1)",
            "=E5",
        ])
        .prop_map(str::to_string),
    ]
}

fn op() -> impl Strategy<Value = Op> {
    let line = 0u8..6;
    let corners = (0u8..6, 0u8..6, 0u8..6, 0u8..6);
    prop_oneof![
        5 => (line.clone(), line.clone(), text()).prop_map(|(r, c, text)| Op::Type(r, c, text)),
        3 => (
            line.clone(),
            line.clone(),
            (1usize..4).prop_flat_map(|width| {
                prop::collection::vec(prop::collection::vec(text(), width), 1..4)
            }),
        )
            .prop_map(|(r, c, rows)| Op::Block(r, c, rows)),
        1 => (corners.clone(), any::<bool>())
            .prop_map(|((a, b, c, d), down)| Op::Fill(a, b, c, d, down)),
        1 => corners.clone().prop_map(|(a, b, c, d)| Op::Clear(a, b, c, d)),
        1 => (corners.clone(), any::<bool>())
            .prop_map(|((a, b, c, d), descending)| Op::Sort(a, b, c, d, descending)),
        2 => (corners, any::<bool>())
            .prop_map(|((a, b, c, d), cut)| Op::Paste(a, b, c, d, cut)),
        3 => (any::<bool>(), any::<bool>(), line.clone(), 1u8..3)
            .prop_map(|(rows, insert, line, count)| Op::Lines(rows, insert, line, count)),
        1 => (line.clone(), any::<bool>()).prop_map(|(row, hidden)| Op::Hide(row, hidden)),
        1 => (line, any::<u8>()).prop_map(|(row, pixels)| Op::Height(row, pixels)),
        1 => Just(Op::AddSheet),
        1 => Just(Op::Duplicate),
        1 => Just(Op::DeleteLast),
        2 => Just(Op::Undo),
        2 => Just(Op::Redo),
    ]
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(96))]

    // Each edit runs on both, and before some of them another edit stops at a random moment on
    // one of the two only.
    #[test]
    fn a_workbook_with_edits_that_stopped_equals_one_that_never_had_them(
        edits in prop::collection::vec((op(), prop::option::of((op(), 0usize..24))), 4..16),
    ) {
        let (mut stopped, mut never) = (book(), book());
        for (index, (edit, bad)) in edits.iter().enumerate() {
            if let Some((bad, moment)) = bad {
                let stop = stop_after(*moment, is_evaluation);
                let ran = stopped.run_edit(|book| bad.run(book));
                stop_nowhere();
                if stop.get() {
                    prop_assert!(ran.is_err());
                } else {
                    let _refused = never.run_edit(|book| bad.run(book));
                }
                assert_same(&stopped, &never, &format!("edit {index} stopped"));
            }
            let ran = stopped.run_edit(|book| edit.run(book));
            let expected = never.run_edit(|book| edit.run(book));
            prop_assert_eq!(ran.is_ok(), expected.is_ok());
            assert_same(&stopped, &never, &format!("edit {index}"));
        }
        assert_same_history(&mut stopped, &mut never, "the whole run");
    }
}

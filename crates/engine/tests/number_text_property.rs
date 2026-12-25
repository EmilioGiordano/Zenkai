// Issue 422: converting text numbers and undoing restores every cell and format, and
// ignored ones follow their cells through moves, undo, redo, save and reopen.
#![allow(clippy::unwrap_used)]

use std::collections::BTreeSet;

use proptest::prelude::*;
use zenkai_engine::{Engine, HeaderRow, Workbook, open_xlsx};
use zenkai_types::{CellPos, ColIdx, Range, RowIdx, SheetId};

const SHEET: SheetId = SheetId(0);

fn pos(row: i64, col: i64) -> CellPos {
    CellPos::new(RowIdx::clamped(row), ColIdx::clamped(col))
}

fn snapshot(book: &Workbook) -> Vec<String> {
    (0..4)
        .flat_map(|row| (0..4).map(move |col| pos(row, col)))
        .map(|at| format!("{at}|{}|{:?}", book.input(SHEET, at), book.cell(SHEET, at)))
        .collect()
}

fn text_strategy() -> impl Strategy<Value = String> {
    prop_oneof![
        Just("49".to_string()),
        Just(" 30 ".to_string()),
        Just("0049".to_string()),
        Just("0.5".to_string()),
        Just("$1,200".to_string()),
        Just("12%".to_string()),
        Just("12.5 €".to_string()),
        Just("$12%".to_string()),
        Just("1E3".to_string()),
        Just("-5".to_string()),
        Just("+5".to_string()),
        Just("(120)".to_string()),
        Just("1,234.50".to_string()),
        Just("1.234".to_string()),
        Just("1,234".to_string()),
        Just("12345678901234567".to_string()),
        Just("apple".to_string()),
        Just("12 apples".to_string()),
        Just("2024-03-02".to_string()),
        Just("".to_string()),
    ]
}

fn converted_value(text: &str) -> Option<f64> {
    match text {
        "49" => Some(49.0),
        " 30 " => Some(30.0),
        "0.5" => Some(0.5),
        "$1,200" => Some(1200.0),
        "12%" => Some(0.12),
        "12.5 €" => Some(12.5),
        "1E3" => Some(1000.0),
        "-5" => Some(-5.0),
        "+5" => Some(5.0),
        "(120)" => Some(-120.0),
        "1,234.50" => Some(1234.5),
        _ => None,
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]
    #[test]
    fn convert_then_undo_restores_every_cell_and_format(cells in prop::collection::vec(text_strategy(), 0..16)) {
        let rows: Vec<Vec<String>> = cells.chunks(4).map(|chunk| {
            let mut row = chunk.to_vec();
            while row.len() < 4 {
                row.push(String::new());
            }
            row
        }).collect();
        let rows: Vec<Vec<String>> = if rows.is_empty() { vec![vec![String::new(); 4]] } else { rows };
        let mut book = Workbook::from_inputs_with_text(&rows, |_| true).unwrap();
        let before = snapshot(&book);
        let converted: u64 = (0..4).flat_map(|row| (0..4).map(move |col| pos(row, col)))
            .filter(|at| book.number_text_flag(SHEET, *at))
            .count() as u64;
        let end = pos(rows.len() as i64 - 1, 3);
        let outcome = book.convert_number_text(SHEET, Range::new(pos(0, 0), end)).unwrap();
        for (row, texts) in rows.iter().enumerate() {
            for (col, text) in texts.iter().enumerate() {
                let at = pos(row as i64, col as i64);
                prop_assert_eq!(book.cell(SHEET, at).number, converted_value(text), "{}", text);
            }
        }
        prop_assert_eq!(outcome.merged, 0);
        prop_assert_eq!(
            outcome.converted + outcome.kept_zeros + outcome.kept_long + outcome.ambiguous,
            converted
        );
        book.undo().unwrap();
        prop_assert_eq!(snapshot(&book), before);
    }
}

#[derive(Clone, Debug)]
enum Edit {
    Ignore(i64, i64),
    Write(i64, i64),
    InsertRows(i64, u32),
    DeleteRows(i64, u32),
    InsertColumns(i64, u16),
    DeleteColumns(i64, u16),
    PasteTwice(i64, i64),
    FindNoDuplicates(i64),
    Refused(i64),
    DeleteSheet,
}

#[derive(Clone, Debug)]
enum Op {
    Edit(Edit),
    Undo,
    Redo,
}

fn op() -> impl Strategy<Value = Op> {
    let edit = prop_oneof![
        4 => (0i64..6, 0i64..5).prop_map(|(row, col)| Edit::Ignore(row, col)),
        2 => (0i64..6, 0i64..5).prop_map(|(row, col)| Edit::Write(row, col)),
        1 => (0i64..6, 1u32..3).prop_map(|(at, count)| Edit::InsertRows(at, count)),
        1 => (0i64..6, 1u32..3).prop_map(|(at, count)| Edit::DeleteRows(at, count)),
        1 => (0i64..5, 1u16..3).prop_map(|(at, count)| Edit::InsertColumns(at, count)),
        1 => (0i64..5, 1u16..3).prop_map(|(at, count)| Edit::DeleteColumns(at, count)),
        2 => (0i64..5, 0i64..5).prop_map(|(row, col)| Edit::PasteTwice(row, col)),
        3 => (0i64..6).prop_map(Edit::FindNoDuplicates),
        3 => (0i64..6).prop_map(Edit::Refused),
        3 => Just(Edit::DeleteSheet),
    ];
    prop_oneof![
        8 => edit.prop_map(Op::Edit),
        3 => Just(Op::Undo),
        2 => Just(Op::Redo),
    ]
}

// Every number of the sheet, by its text, which no two cells share, and whether it is ignored.
fn ignores(book: &Workbook) -> Vec<(CellPos, String, bool)> {
    let mut cells = book.filled_cells(SHEET);
    cells.sort_by_key(|at| (at.row, at.col));
    cells
        .into_iter()
        .map(|at| (at, book.input(SHEET, at), !book.number_text_flag(SHEET, at)))
        .filter(|(_, text, _)| !text.is_empty())
        .collect()
}

// Whether the edit made an undo step. `number` and the one after it are in no cell yet.
fn apply(book: &mut Workbook, edit: &Edit, number: usize) -> bool {
    match *edit {
        Edit::Ignore(row, col) => {
            return book
                .ignore_number_text(SHEET, &[pos(row, col)], true)
                .unwrap()
                > 0;
        }
        Edit::Write(row, col) => {
            // Cells inserted before the first line have no Text format, so a number there is not
            // text.
            if book.input(SHEET, pos(row, col)).is_empty() {
                return false;
            }
            book.set_input(SHEET, pos(row, col), &number.to_string())
        }
        Edit::InsertRows(at, count) => book.insert_rows(SHEET, RowIdx::clamped(at), count),
        Edit::DeleteRows(at, count) => book.delete_rows(SHEET, RowIdx::clamped(at), count),
        Edit::InsertColumns(at, count) => book.insert_columns(SHEET, ColIdx::clamped(at), count),
        Edit::DeleteColumns(at, count) => book.delete_columns(SHEET, ColIdx::clamped(at), count),
        Edit::PasteTwice(row, col) => {
            let cells = [(pos(row, col), number), (pos(row + 1, col), number + 1)];
            if cells
                .iter()
                .any(|(at, _)| book.input(SHEET, *at).is_empty())
            {
                return false;
            }
            book.as_one_undo_step(|book| {
                cells.iter().try_for_each(|(at, number)| {
                    book.set_inputs(SHEET, *at, &[vec![number.to_string()]])
                })
            })
        }
        Edit::FindNoDuplicates(row) => {
            let line = Range::new(pos(row, 0), pos(row, 4));
            let key = [ColIdx::clamped(0)];
            let rows = book
                .remove_duplicate_rows(SHEET, line, HeaderRow::Absent, &key)
                .unwrap();
            assert_eq!(rows.removed, 0);
            return false;
        }
        Edit::Refused(row) => {
            let line = Range::new(pos(row, 0), pos(row, 4));
            let key = [ColIdx::clamped(9)];
            book.remove_duplicate_rows(SHEET, line, HeaderRow::Absent, &key)
                .unwrap_err();
            return false;
        }
        Edit::DeleteSheet => return book.delete_sheet(SHEET).is_ok(),
    }
    .unwrap();
    true
}

// What a random mix reaches too seldom to count on.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum RarePath {
    DeleteUndone,
    Refused,
    NoStep,
}

impl RarePath {
    const ALL: [RarePath; 3] = [RarePath::DeleteUndone, RarePath::Refused, RarePath::NoStep];

    fn over(self, row: i64) -> Vec<Op> {
        match self {
            RarePath::DeleteUndone => vec![Op::Edit(Edit::DeleteSheet), Op::Undo],
            RarePath::Refused => vec![Op::Edit(Edit::Refused(row))],
            RarePath::NoStep => vec![Op::Edit(Edit::FindNoDuplicates(row))],
        }
    }
}

fn has_ignored(step: &[(CellPos, String, bool)], rows: std::ops::Range<u32>) -> bool {
    step.iter()
        .any(|(at, _, ignored)| *ignored && rows.contains(&at.row.get()))
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]
    #[test]
    fn ignores_follow_their_cells_through_moves_undo_and_redo(
        ops in prop::collection::vec(op(), 1..20)
    ) {
        follow_ignores(ops)?;
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]
    #[test]
    fn ignores_stay_through_a_deleted_sheet_put_back_and_commands_that_write_nothing(
        (row, col) in (0i64..6, 0i64..5),
        later in prop::collection::vec(op(), 0..8)
    ) {
        for path in RarePath::ALL {
            let mut ops = vec![Op::Edit(Edit::Ignore(row, col))];
            ops.extend(path.over(row));
            ops.extend(later.iter().cloned());
            let reached = follow_ignores(ops)?;
            prop_assert!(reached.contains(&path), "{:?}", path);
        }
    }
}

// The rare paths `ops` took with an ignored cell there to lose.
fn follow_ignores(ops: Vec<Op>) -> Result<BTreeSet<RarePath>, TestCaseError> {
    let mut reached = BTreeSet::new();
    let rows: Vec<Vec<String>> = (0..6)
        .map(|row| (0..5).map(|col| (10 + row * 5 + col).to_string()).collect())
        .collect();
    let mut book = Workbook::from_inputs_with_text(&rows, |_| true).unwrap();
    book.add_sheet().unwrap();
    let mut steps = vec![ignores(&book)];
    let mut current = 0;
    for (index, op) in ops.into_iter().enumerate() {
        match op {
            Op::Undo if current == 0 => continue,
            Op::Redo if current + 1 == steps.len() => continue,
            Op::Undo => {
                let sheets = book.sheets().len();
                book.undo().unwrap();
                current -= 1;
                if book.sheets().len() > sheets && has_ignored(&steps[current], 0..u32::MAX) {
                    reached.insert(RarePath::DeleteUndone);
                }
            }
            Op::Redo => {
                book.redo().unwrap();
                current += 1;
            }
            Op::Edit(edit) => {
                let mut ignored: BTreeSet<String> = steps[current]
                    .iter()
                    .filter(|(_, _, ignored)| *ignored)
                    .map(|(_, text, _)| text.clone())
                    .collect();
                if let Edit::Ignore(row, col) = edit {
                    ignored.insert(book.input(SHEET, pos(row, col)));
                }
                if !apply(&mut book, &edit, 1000 + 2 * index) {
                    prop_assert_eq!(&ignores(&book), &steps[current]);
                    let path = match edit {
                        Edit::Refused(row) => Some((RarePath::Refused, row)),
                        Edit::FindNoDuplicates(row) => Some((RarePath::NoStep, row)),
                        _ => None,
                    };
                    if let Some((path, row)) = path {
                        let row = RowIdx::clamped(row).get();
                        if has_ignored(&steps[current], row..row + 1) {
                            reached.insert(path);
                        }
                    }
                    continue;
                }
                let now = ignores(&book);
                for (at, text, is_ignored) in &now {
                    prop_assert_eq!(*is_ignored, ignored.contains(text), "{}", at);
                }
                steps.truncate(current + 1);
                steps.push(now);
                current += 1;
            }
        }
        prop_assert_eq!(&ignores(&book), &steps[current]);
    }
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("book.xlsx");
    std::fs::write(&path, book.to_xlsx().unwrap()).unwrap();
    let reopened = open_xlsx(&path).unwrap().workbook;
    prop_assert_eq!(ignores(&reopened), ignores(&book));
    Ok(reached)
}

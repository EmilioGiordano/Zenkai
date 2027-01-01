// What Excel was measured to do with the rows hidden by hand (#1142), and the titles beside them.

use zenkai_types::Range;

use super::{DATA, pos};
use crate::error::EngineError;
use crate::workbook::{Engine, Workbook};

type Sort = fn(&mut Workbook) -> Result<(), EngineError>;

const RECORDS: [[&str; 2]; 5] = [
    ["5", "r1"],
    ["4", "r2"],
    ["3", "r3"],
    ["2", "r4"],
    ["1", "r5"],
];

fn book_of(rows: &[[&str; 2]], hidden: u32) -> Workbook {
    let inputs: Vec<Vec<String>> = rows
        .iter()
        .map(|row| row.iter().map(ToString::to_string).collect())
        .collect();
    let mut book = Workbook::new_empty().unwrap();
    book.set_inputs(DATA, pos(0, 0), &inputs).unwrap();
    book.set_rows_hidden(DATA, Range::single(pos(hidden, 0)), true)
        .unwrap();
    book
}

fn records(book: &Workbook, first: u32, last: u32) -> Vec<String> {
    (first..=last)
        .map(|row| {
            [0, 1]
                .map(|column| book.input(DATA, pos(row, column)))
                .join(" ")
        })
        .collect()
}

fn sort(book: &mut Workbook, first: u32, last: u32) -> Result<(), EngineError> {
    let range = Range::new(pos(first, 0), pos(last, 1));
    book.sort(DATA, range, pos(0, 0).col, false)
}

#[test]
fn a_row_hidden_by_hand_stays_in_place() {
    for (hidden, sorted) in [
        (1, ["1 r5", "4 r2", "2 r4", "3 r3", "5 r1"]),
        (2, ["1 r5", "2 r4", "3 r3", "4 r2", "5 r1"]),
    ] {
        let mut book = book_of(&RECORDS, hidden);
        let before = records(&book, 0, 4);
        sort(&mut book, 0, 4).unwrap();
        assert_eq!(records(&book, 0, 4), sorted);
        book.undo().unwrap();
        assert_eq!(records(&book, 0, 4), before);
        book.redo().unwrap();
        assert_eq!(records(&book, 0, 4), sorted);
    }
}

#[test]
fn a_row_hidden_by_hand_stays_in_place_under_a_filter_that_hides_nothing() {
    let rows = [&[["Key", "Record"]][..], &RECORDS].concat();
    let sorts: [Sort; 3] = [
        |book| sort(book, 0, 5),
        |book| sort(book, 1, 5),
        |book| book.sort_filter(DATA, pos(0, 0).col, false),
    ];
    for sort in sorts {
        let mut book = book_of(&rows, 2);
        book.toggle_auto_filter(DATA, Range::new(pos(0, 0), pos(5, 1)))
            .unwrap();
        sort(&mut book).unwrap();
        assert_eq!(
            records(&book, 0, 5),
            ["Key Record", "1 r5", "4 r2", "2 r4", "3 r3", "5 r1"]
        );
    }
}

#[test]
fn hidden_titles_stay_above_the_records() {
    let rows = [&[["Key", "Record"]][..], &RECORDS].concat();
    let mut book = book_of(&rows, 0);
    sort(&mut book, 0, 5).unwrap();
    assert_eq!(
        records(&book, 0, 5),
        ["Key Record", "1 r5", "2 r4", "3 r3", "4 r2", "5 r1"]
    );
}

#[test]
fn a_hidden_row_counts_in_the_guess_of_the_titles() {
    let rows = [["Key", "Record"], ["none", "r1"], ["2", "3"], ["1", "4"]];
    let mut book = book_of(&rows, 1);
    sort(&mut book, 0, 3).unwrap();
    assert_eq!(
        records(&book, 0, 3),
        ["1 4", "none r1", "2 3", "Key Record"]
    );
}

#[test]
fn a_hidden_row_keeps_its_formula_and_the_error_it_ignores() {
    let rows = [
        ["5", "r1"],
        ["4", "=A1*10"],
        ["3", "'7"],
        ["2", "r4"],
        ["1", "r5"],
    ];
    let mut book = book_of(&rows, 1);
    let (formula, number_text) = (pos(1, 1), pos(2, 1));
    book.set_rows_hidden(DATA, Range::single(number_text), true)
        .unwrap();
    assert_eq!(
        book.ignore_number_text(DATA, &[number_text], true).unwrap(),
        1
    );
    let before = records(&book, 0, 4);
    let state = |book: &Workbook| {
        (
            book.cell(DATA, formula).text.to_string(),
            book.number_text_ignored(DATA, number_text),
        )
    };
    assert_eq!(state(&book), ("50".to_string(), true));
    sort(&mut book, 0, 4).unwrap();
    let sorted = records(&book, 0, 4);
    assert_eq!(sorted[1..3], before[1..3]);
    assert_eq!(
        [&sorted[0], &sorted[3], &sorted[4]],
        ["1 r5", "2 r4", "5 r1"]
    );
    assert_eq!(state(&book), ("10".to_string(), true));
    book.undo().unwrap();
    assert_eq!(records(&book, 0, 4), before);
    assert_eq!(state(&book), ("50".to_string(), true));
    book.redo().unwrap();
    assert_eq!(records(&book, 0, 4), sorted);
    assert_eq!(state(&book), ("10".to_string(), true));
}

#[test]
fn a_sort_with_one_row_that_shows_leaves_no_undo_step() {
    let mut book = book_of(&RECORDS[..2], 0);
    let depth = book.undo_depth();
    sort(&mut book, 0, 1).unwrap();
    assert_eq!(records(&book, 0, 1), ["5 r1", "4 r2"]);
    assert_eq!(book.undo_depth(), depth);
}

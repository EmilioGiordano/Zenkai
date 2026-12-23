#![allow(clippy::unwrap_used)]

use std::sync::atomic::AtomicBool;

use zenkai_engine::find::{Case, Extent, Matcher, Replaced, Scope, replace_all};
use zenkai_engine::{Engine, Workbook, YearlessDates};
use zenkai_types::{CellPos, Language, Range, SheetId};

const SHEET: SheetId = SheetId(0);
const COLUMNS: usize = 4;
const DATES: YearlessDates = YearlessDates {
    language: Language::English,
    this_year: 2026,
};

// Text, a number, a formula and a percentage in every row, each holding `digit` once.
fn rows(count: usize, digit: char) -> Vec<Vec<String>> {
    (0..count)
        .map(|index| {
            let other = 2 + index % 2;
            vec![
                format!("item {digit} of {}", "abcd".repeat(1 + index % 3)),
                format!("{other}{digit}.5"),
                format!("=SUM($F$9,{digit},{other})"),
                format!("{digit}{other}%"),
            ]
        })
        .collect()
}

fn book(count: usize, digit: char) -> Workbook {
    let mut book = Workbook::new_empty().unwrap();
    book.set_input(SHEET, CellPos::parse_a1("F9").unwrap(), "40")
        .unwrap();
    book.set_inputs(SHEET, CellPos::default(), &rows(count, digit))
        .unwrap();
    book
}

// What every cell holds, shows and is formatted as.
fn cells(book: &Workbook) -> Vec<(String, String, String)> {
    let end = book.used_end(SHEET);
    Range::new(CellPos::default(), end)
        .positions()
        .map(|pos| {
            let view = book.cell(SHEET, pos);
            (book.input(SHEET, pos), view.text, view.style.num_fmt)
        })
        .collect()
}

fn inputs(book: &Workbook) -> Vec<String> {
    Range::new(CellPos::default(), book.used_end(SHEET))
        .positions()
        .map(|pos| book.input(SHEET, pos))
        .collect()
}

fn replace_ones(book: &mut Workbook) -> usize {
    let (outcome, result) = replace_all(
        book,
        &Matcher::new("1", Case::Ignore, Extent::Part).unwrap(),
        "7",
        &Scope::Sheets(vec![SHEET]),
        DATES,
        &AtomicBool::new(false),
    );
    result.unwrap();
    match outcome {
        Replaced::All { cells, skipped: 0 } => cells,
        other => panic!("{other:?}"),
    }
}

#[test]
fn replace_all_leaves_what_typing_the_result_does() {
    const ROWS: usize = 600;
    let mut replaced = book(ROWS, '1');
    let original = cells(&replaced);
    let typed = cells(&book(ROWS, '7'));
    assert_eq!(replace_ones(&mut replaced), ROWS * COLUMNS);
    assert_eq!(cells(&replaced), typed);
    replaced.undo().unwrap();
    assert_eq!(cells(&replaced), original);
    replaced.redo().unwrap();
    assert_eq!(cells(&replaced), typed);
}

#[test]
fn replace_all_changes_more_than_a_hundred_thousand_cells_in_one_undo_step() {
    const ROWS: usize = 50_100;
    let mut texts_and_numbers = rows(ROWS, '1');
    for row in &mut texts_and_numbers {
        row.truncate(2);
    }
    let mut book = Workbook::new_empty().unwrap();
    book.set_inputs(SHEET, CellPos::default(), &texts_and_numbers)
        .unwrap();
    let original = inputs(&book);
    let depth = book.undo_depth();
    assert_eq!(replace_ones(&mut book), ROWS * 2);
    let replaced = inputs(&book);
    let expected: Vec<String> = original
        .iter()
        .map(|input| input.replace('1', "7"))
        .collect();
    assert!(replaced == expected);
    assert_eq!(book.undo_depth(), depth + 1);
    book.undo().unwrap();
    assert!(inputs(&book) == original);
    book.redo().unwrap();
    assert!(inputs(&book) == replaced);
}

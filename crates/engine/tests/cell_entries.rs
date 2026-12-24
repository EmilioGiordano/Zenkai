// Issue 786: a cell read with `cell_entry`, written over and restored holds the same value, type
// and number format, whatever was written over it.
#![allow(clippy::unwrap_used)]

use proptest::prelude::*;
use zenkai_engine::{CellEntry, Engine, Workbook, YearlessDates};
use zenkai_types::{CellPos, CellView, Language, Range, SheetId, ValueKind};

const SHEET: SheetId = SheetId(0);

fn at(a1: &str) -> CellPos {
    CellPos::parse_a1(a1).unwrap()
}

fn cells() -> [CellPos; 4] {
    ["A1", "A2", "A3", "A4"].map(at)
}

fn enter(book: &mut Workbook, pos: CellPos, text: &str) {
    let dates = YearlessDates {
        language: Language::Spanish,
        this_year: 2026,
    };
    book.enter_typed(SHEET, pos, text, dates).unwrap();
}

fn views(book: &Workbook) -> Vec<(CellView, String)> {
    cells()
        .iter()
        .map(|pos| (book.cell(SHEET, *pos), book.input(SHEET, *pos)))
        .collect()
}

fn entries(book: &Workbook) -> Vec<Vec<CellEntry>> {
    cells()
        .iter()
        .map(|pos| vec![book.cell_entry(SHEET, *pos)])
        .collect()
}

fn write_over(book: &mut Workbook, inputs: [&str; 4]) {
    let rows: Vec<Vec<String>> = inputs.iter().map(|text| vec![text.to_string()]).collect();
    book.set_inputs(SHEET, at("A1"), &rows).unwrap();
}

fn assert_restored(book: &mut Workbook, over: [&str; 4]) {
    let before = views(book);
    let kept = entries(book);
    write_over(book, over);
    let written = views(book);
    book.restore_entries(SHEET, at("A1"), &kept).unwrap();
    assert_eq!(views(book), before, "{over:?}");
    book.undo().unwrap();
    assert_eq!(views(book), written, "{over:?}");
    book.redo().unwrap();
    assert_eq!(views(book), before, "{over:?}");
}

const WRITTEN_OVER: [[&str; 4]; 6] = [
    ["x", "x", "x", "x"],
    ["5/3/2026", "5/3/2026", "5/3/2026", "5/3/2026"],
    ["12%", "$7", "10:30", "=TODAY()"],
    ["", "", "", ""],
    ["7", "7.5", "'7", "TRUE"],
    ["$7", "12%", "=1/0", "#N/A"],
];

#[test]
fn times_dates_percents_and_currencies_come_back_as_they_were() {
    for typed in [
        ["10:30", "10:30:15 PM", "25:30", "0:10:07,250"],
        ["5/3/2026", "31/12/2026", "5/3/2026 10:30", "1/2"],
        ["12%", "12.5%", "$1,234.50", "7€"],
        ["1/3", "0.1", "-5", "1e20"],
    ] {
        for over in WRITTEN_OVER {
            let mut book = Workbook::new_empty().unwrap();
            for (pos, text) in cells().into_iter().zip(typed) {
                enter(&mut book, pos, text);
            }
            assert_restored(&mut book, over);
        }
    }
}

#[test]
fn texts_formulas_and_empty_cells_come_back_as_they_were() {
    for (code, held) in [
        ("general", ["'5/3/2026", "'10:30", "=A1&\"x\"", ""]),
        ("general", ["-10:30", "TRUE", "#N/A", "'=1+1"]),
        ("@", ["10:30", "007", "=1+1", ""]),
        ("d/m/yyyy", ["'5/3/2026", "x", "=1+1", ""]),
    ] {
        for over in WRITTEN_OVER {
            let mut book = Workbook::new_empty().unwrap();
            let range = Range::parse_a1("A1:A4").unwrap();
            book.set_number_format(SHEET, range, code).unwrap();
            write_over(&mut book, held);
            assert_restored(&mut book, over);
        }
    }
}

#[test]
fn a_number_under_a_text_format_comes_back_as_a_number() {
    for over in WRITTEN_OVER {
        let mut book = Workbook::new_empty().unwrap();
        write_over(&mut book, ["5", "=2+3", "0.25", "TRUE"]);
        let range = Range::parse_a1("A1:A4").unwrap();
        book.set_number_format(SHEET, range, "@").unwrap();
        assert_eq!(book.cell(SHEET, at("A1")).kind, ValueKind::Number);
        assert_restored(&mut book, over);
    }
}

fn a_spill() -> Workbook {
    let mut book = Workbook::new_empty().unwrap();
    book.set_input(SHEET, at("A1"), "=SEQUENCE(3)").unwrap();
    assert_eq!(shown(&book), ["1", "2", "3", ""]);
    book
}

fn shown(book: &Workbook) -> [String; 4] {
    cells().map(|pos| book.cell(SHEET, pos).text)
}

fn assert_spills_from_a1(book: &mut Workbook) {
    assert_eq!(shown(book), ["1", "2", "3", ""]);
    book.set_input(SHEET, at("A1"), "=SEQUENCE(3,1,5)").unwrap();
    assert_eq!(shown(book), ["5", "6", "7", ""]);
}

#[test]
fn a_cell_of_a_spill_written_over_alone_spills_again() {
    let mut book = a_spill();
    let kept = vec![vec![book.cell_entry(SHEET, at("A2"))]];
    book.set_input(SHEET, at("A2"), "x").unwrap();
    assert_eq!(shown(&book), ["#SPILL!", "x", "", ""]);
    book.restore_entries(SHEET, at("A2"), &kept).unwrap();
    assert_spills_from_a1(&mut book);
}

#[test]
fn a_whole_spill_written_over_spills_again() {
    for over in [["x", "x", "x", ""], ["x", "2", "3", ""], ["9", "", "", "7"]] {
        let mut book = a_spill();
        assert_restored(&mut book, over);
        assert_spills_from_a1(&mut book);
    }
}

#[test]
fn a_cell_of_a_spill_is_not_the_value_it_shows() {
    let mut book = a_spill();
    let spilled = entries(&book);
    write_over(&mut book, ["x", "2", "3", ""]);
    let written = entries(&book);
    assert_ne!(spilled[1], written[1]);
    assert_ne!(spilled[2], written[2]);
    assert_eq!(spilled[3], written[3]);
}

#[test]
fn a_spilled_cell_is_as_written_only_while_the_same_formula_spills_there() {
    let mut book = a_spill();
    let before = CellEntry::from("8");
    let written = book.cell_entry(SHEET, at("A2"));
    let holds = |book: &mut Workbook, a1: &str, text: &str| {
        book.set_input(SHEET, at(a1), text).unwrap();
        book.still_holds(SHEET, at("A2"), &written, &before)
    };
    assert!(holds(&mut book, "D1", "1"));
    assert!(!holds(&mut book, "A1", "=SEQUENCE(3,1,100)"));
    assert!(holds(&mut book, "A1", "=SEQUENCE(3)"));
    assert!(holds(&mut book, "A1", "x"), "the spill is gone");
    assert!(!holds(&mut book, "A2", "=SEQUENCE(3)"));
}

proptest! {
    #[test]
    fn any_number_comes_back_exactly(
        value in prop_oneof![0.0..1.0_f64, -1e6..1e6_f64, any::<i32>().prop_map(f64::from)],
        code in prop::sample::select(vec!["general", "h:mm", "d/m/yyyy", "0%", "#,##0.00", "@"]),
        over in prop::sample::select(WRITTEN_OVER.to_vec()),
    ) {
        let mut book = Workbook::new_empty().unwrap();
        book.set_input(SHEET, at("A1"), &value.to_string()).unwrap();
        book.set_number_format(SHEET, Range::single(at("A1")), code).unwrap();
        let before = book.cell(SHEET, at("A1"));
        prop_assert_eq!(before.number, Some(value));
        let kept = entries(&book);
        write_over(&mut book, over);
        book.restore_entries(SHEET, at("A1"), &kept).unwrap();
        prop_assert_eq!(book.cell(SHEET, at("A1")), before);
    }
}

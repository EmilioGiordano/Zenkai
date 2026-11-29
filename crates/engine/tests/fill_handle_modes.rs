// Spec (#386): a double click on the fill handle fills down to the end of the neighbouring
// data without overwriting anything, in one undo step, and holding the modifier while
// dragging swaps copying and continuing a series.
#![allow(clippy::unwrap_used)]

use proptest::prelude::*;
use zenkai_engine::{
    Engine, EngineError, FillDirection, FillMode, FillOutlook, FilledDown, Workbook,
};
use zenkai_types::{CellPos, ColIdx, Range, RowIdx, SheetId, ShownValues};

const SHEET: SheetId = SheetId(0);

fn pos(a1: &str) -> CellPos {
    CellPos::parse_a1(a1).unwrap()
}

fn range(a1: &str) -> Range {
    Range::parse_a1(a1).unwrap()
}

fn row(number: u32) -> RowIdx {
    RowIdx::clamped(i64::from(number) - 1)
}

fn column_of(values: impl IntoIterator<Item = String>) -> Vec<Vec<String>> {
    values.into_iter().map(|value| vec![value]).collect()
}

fn inputs(book: &Workbook, letter: char, rows: std::ops::RangeInclusive<u32>) -> Vec<String> {
    rows.map(|number| {
        let col = ColIdx::clamped(i64::from(u8::try_from(letter).unwrap() - b'A'));
        book.input(SHEET, CellPos::new(row(number), col))
    })
    .collect()
}

fn filled_to(number: u32, stopped_before: Option<u32>) -> FilledDown {
    FilledDown::Filled {
        last: row(number),
        stopped_before: stopped_before.map(row),
    }
}

fn beside_a_column(rows: u32) -> Workbook {
    let mut book = Workbook::new_empty().unwrap();
    let values = column_of((1..=rows).map(|n| n.to_string()));
    book.set_inputs(SHEET, pos("A1"), &values).unwrap();
    book.set_input(SHEET, pos("B1"), "=A1*2").unwrap();
    book
}

#[test]
fn a_double_click_next_to_a_500_row_column_fills_500_rows() {
    let mut book = beside_a_column(500);
    let filled = book
        .fill_down_to_data(SHEET, range("B1:B1"), FillMode::Auto)
        .unwrap();
    assert_eq!(filled, filled_to(500, None));
    assert_eq!(inputs(&book, 'B', 1..=3), ["=A1*2", "=A2*2", "=A3*2"]);
    assert_eq!(inputs(&book, 'B', 500..=501), ["=A500*2", ""]);
    assert_eq!(book.cell(SHEET, pos("B500")).number, Some(1000.0));
}

#[test]
fn the_fill_is_one_undo_step() {
    let mut book = beside_a_column(500);
    book.fill_down_to_data(SHEET, range("B1:B1"), FillMode::Auto)
        .unwrap();
    book.undo().unwrap();
    assert_eq!(inputs(&book, 'B', 1..=3), ["=A1*2", "", ""]);
    assert_eq!(inputs(&book, 'B', 500..=500), [""]);
    book.redo().unwrap();
    assert_eq!(inputs(&book, 'B', 500..=500), ["=A500*2"]);
}

#[test]
fn the_right_neighbour_is_used_when_the_left_one_is_empty() {
    let mut book = Workbook::new_empty().unwrap();
    let values = column_of((1..=4).map(|n| n.to_string()));
    book.set_inputs(SHEET, pos("C1"), &values).unwrap();
    book.set_input(SHEET, pos("B1"), "=C1+1").unwrap();
    let filled = book
        .fill_down_to_data(SHEET, range("B1:B1"), FillMode::Auto)
        .unwrap();
    assert_eq!(filled, filled_to(4, None));
    assert_eq!(
        inputs(&book, 'B', 1..=4),
        ["=C1+1", "=C2+1", "=C3+1", "=C4+1"]
    );
}

#[test]
fn a_gap_in_the_neighbour_ends_the_fill() {
    let mut book = Workbook::new_empty().unwrap();
    let values = column_of(["1", "2", "3", "", "5", "6"].map(String::from));
    book.set_inputs(SHEET, pos("A1"), &values).unwrap();
    book.set_input(SHEET, pos("B1"), "=A1").unwrap();
    let filled = book
        .fill_down_to_data(SHEET, range("B1:B1"), FillMode::Auto)
        .unwrap();
    assert_eq!(filled, filled_to(3, None));
    assert_eq!(inputs(&book, 'B', 4..=6), ["", "", ""]);
}

#[test]
fn the_fill_stops_above_existing_data_and_never_overwrites_it() {
    let mut book = beside_a_column(6);
    book.set_input(SHEET, pos("B5"), "Total").unwrap();
    let filled = book
        .fill_down_to_data(SHEET, range("B1:B1"), FillMode::Auto)
        .unwrap();
    assert_eq!(filled, filled_to(4, Some(5)));
    assert_eq!(
        inputs(&book, 'B', 1..=6),
        ["=A1*2", "=A2*2", "=A3*2", "=A4*2", "Total", ""]
    );
}

#[test]
fn several_columns_fill_to_the_same_row() {
    let mut book = beside_a_column(5);
    book.set_inputs(
        SHEET,
        pos("B1"),
        &[vec!["=A1*2".to_string(), "=A1*3".to_string()]],
    )
    .unwrap();
    let filled = book
        .fill_down_to_data(SHEET, range("B1:C1"), FillMode::Auto)
        .unwrap();
    assert_eq!(filled, filled_to(5, None));
    assert_eq!(inputs(&book, 'B', 5..=5), ["=A5*2"]);
    assert_eq!(inputs(&book, 'C', 5..=5), ["=A5*3"]);
}

fn filtered_book() -> Workbook {
    let mut book = Workbook::new_empty().unwrap();
    let table = [
        ["Name", "Qty", ""],
        ["x", "1", "=B2*2"],
        ["y", "2", ""],
        ["x", "3", ""],
        ["z", "4", ""],
        ["Y", "5", ""],
        ["", "6", ""],
    ]
    .map(|cells| cells.map(String::from).to_vec());
    book.set_inputs(SHEET, pos("A1"), &table).unwrap();
    book.toggle_auto_filter(SHEET, range("A1:B7")).unwrap();
    let shown = ShownValues {
        values: ["x", "z"].map(String::from).to_vec(),
        blanks: false,
    };
    book.set_column_filter(SHEET, ColIdx::clamped(0), Some(shown))
        .unwrap();
    book
}

#[test]
fn rows_hidden_by_a_filter_are_skipped() {
    let mut book = filtered_book();
    let filled = book
        .fill_down_to_data(SHEET, range("C2:C2"), FillMode::Auto)
        .unwrap();
    assert_eq!(filled, filled_to(7, None));
    assert_eq!(
        inputs(&book, 'C', 2..=7),
        ["=B2*2", "", "=B4*2", "=B5*2", "", ""]
    );
    book.undo().unwrap();
    assert_eq!(inputs(&book, 'C', 2..=7), ["=B2*2", "", "", "", "", ""]);
}

#[test]
fn rows_hidden_by_hand_are_filled() {
    let mut book = beside_a_column(4);
    book.set_rows_hidden(SHEET, range("A3:A3"), true).unwrap();
    book.fill_down_to_data(SHEET, range("B1:B1"), FillMode::Auto)
        .unwrap();
    assert_eq!(inputs(&book, 'B', 3..=3), ["=A3*2"]);
}

#[test]
fn nothing_to_fill_changes_nothing_and_records_no_undo_step() {
    let mut book = Workbook::new_empty().unwrap();
    book.set_input(SHEET, pos("B1"), "7").unwrap();
    let none_beside = book
        .fill_down_to_data(SHEET, range("B1:B1"), FillMode::Auto)
        .unwrap();
    assert_eq!(none_beside, FilledDown::Nothing);

    let mut book = beside_a_column(6);
    book.set_input(SHEET, pos("B2"), "taken").unwrap();
    let taken_below = book
        .fill_down_to_data(SHEET, range("B1:B1"), FillMode::Auto)
        .unwrap();
    assert_eq!(taken_below, FilledDown::Nothing);
    book.undo().unwrap();
    assert_eq!(inputs(&book, 'B', 1..=2), ["=A1*2", ""]);
}

fn filled_inputs(setup: &[&str], extra: u32, mode: FillMode) -> Vec<String> {
    let mut book = Workbook::new_empty().unwrap();
    let values = column_of(setup.iter().map(ToString::to_string));
    book.set_inputs(SHEET, pos("A1"), &values).unwrap();
    let count = u32::try_from(setup.len()).unwrap();
    let source = Range::new(pos("A1"), CellPos::new(row(count), ColIdx::clamped(0)));
    let target = Range::new(
        pos("A1"),
        CellPos::new(row(count + extra), ColIdx::clamped(0)),
    );
    book.extend(SHEET, source, target, mode).unwrap();
    inputs(&book, 'A', count + 1..=count + extra)
}

#[test]
fn one_number_copies_by_default_and_counts_up_with_the_modifier() {
    assert_eq!(filled_inputs(&["5"], 3, FillMode::Auto), ["5", "5", "5"]);
    assert_eq!(filled_inputs(&["5"], 3, FillMode::Copy), ["5", "5", "5"]);
    assert_eq!(filled_inputs(&["5"], 3, FillMode::Series), ["6", "7", "8"]);
}

#[test]
fn two_numbers_continue_by_default_and_repeat_the_pair_with_the_modifier() {
    assert_eq!(
        filled_inputs(&["1", "2"], 4, FillMode::Auto),
        ["3", "4", "5", "6"]
    );
    assert_eq!(
        filled_inputs(&["1", "2"], 4, FillMode::Series),
        ["3", "4", "5", "6"]
    );
    assert_eq!(
        filled_inputs(&["1", "2"], 4, FillMode::Copy),
        ["1", "2", "1", "2"]
    );
}

#[test]
fn text_ending_in_a_number_counts_up_by_default_and_repeats_with_the_modifier() {
    assert_eq!(
        filled_inputs(&["Item 1"], 3, FillMode::Auto),
        ["Item 2", "Item 3", "Item 4"]
    );
    assert_eq!(
        filled_inputs(&["Item 1"], 3, FillMode::Copy),
        ["Item 1", "Item 1", "Item 1"]
    );
}

#[test]
fn plain_text_and_formulas_copy_in_every_mode() {
    for mode in [FillMode::Auto, FillMode::Copy, FillMode::Series] {
        assert_eq!(
            filled_inputs(&["North"], 2, mode),
            ["North", "North"],
            "{mode:?}"
        );
    }
    let mut book = beside_a_column(3);
    for mode in [FillMode::Auto, FillMode::Copy, FillMode::Series] {
        book.extend(SHEET, range("B1:B1"), range("B1:B3"), mode)
            .unwrap();
        assert_eq!(inputs(&book, 'B', 2..=3), ["=A2*2", "=A3*2"], "{mode:?}");
        book.undo().unwrap();
    }
}

#[test]
fn a_date_counts_up_by_default_and_repeats_with_the_modifier() {
    let dates = |mode| {
        let mut book = Workbook::new_empty().unwrap();
        book.set_input(SHEET, pos("A1"), "3/15/2024").unwrap();
        let format = book.cell(SHEET, pos("A1")).style.num_fmt;
        book.extend(SHEET, range("A1:A1"), range("A1:A3"), mode)
            .unwrap();
        let cells: Vec<_> = ["A1", "A2", "A3"]
            .into_iter()
            .map(|a1| book.cell(SHEET, pos(a1)))
            .collect();
        assert!(cells.iter().all(|cell| cell.style.num_fmt == format));
        cells
            .iter()
            .map(|cell| cell.number.unwrap())
            .collect::<Vec<_>>()
    };
    let first = dates(FillMode::Copy)[0];
    assert_eq!(dates(FillMode::Auto), [first, first + 1.0, first + 2.0]);
    assert_eq!(dates(FillMode::Series), [first, first + 1.0, first + 2.0]);
    assert_eq!(dates(FillMode::Copy), [first, first, first]);
}

#[test]
fn the_modifier_works_along_a_row_too() {
    let mut book = Workbook::new_empty().unwrap();
    book.set_input(SHEET, pos("A1"), "5").unwrap();
    book.extend(SHEET, range("A1:A1"), range("A1:D1"), FillMode::Series)
        .unwrap();
    let row_one: Vec<String> = ["A1", "B1", "C1", "D1"]
        .into_iter()
        .map(|a1| book.input(SHEET, pos(a1)))
        .collect();
    assert_eq!(row_one, ["5", "6", "7", "8"]);
    book.undo().unwrap();
    assert_eq!(book.input(SHEET, pos("B1")), "");
}

#[test]
fn a_mode_fill_is_one_undo_step() {
    let mut book = Workbook::new_empty().unwrap();
    book.set_input(SHEET, pos("A1"), "5").unwrap();
    book.extend(SHEET, range("A1:A1"), range("A1:A6"), FillMode::Series)
        .unwrap();
    book.undo().unwrap();
    assert_eq!(inputs(&book, 'A', 1..=6), ["5", "", "", "", "", ""]);
}

#[test]
fn the_outlook_names_what_the_modifier_changes() {
    let outlook = |cells: &[&str]| {
        let mut book = Workbook::new_empty().unwrap();
        book.set_inputs(
            SHEET,
            pos("A1"),
            &column_of(cells.iter().map(ToString::to_string)),
        )
        .unwrap();
        let count = u32::try_from(cells.len()).unwrap();
        let source = Range::new(pos("A1"), CellPos::new(row(count), ColIdx::clamped(0)));
        book.fill_outlook(SHEET, source, FillDirection::Down)
    };
    assert_eq!(outlook(&["1", "2"]), FillOutlook::Series);
    assert_eq!(outlook(&["Item 1"]), FillOutlook::Series);
    assert_eq!(outlook(&["5"]), FillOutlook::Copies);
    assert_eq!(outlook(&["North"]), FillOutlook::CopiesOnly);
    assert_eq!(outlook(&["=1+1"]), FillOutlook::CopiesOnly);
    assert_eq!(outlook(&["5"]).toggled(), FillMode::Series);
    assert_eq!(outlook(&["1", "2"]).toggled(), FillMode::Copy);
    assert_eq!(outlook(&["North"]).toggled(), FillMode::Copy);
}

#[test]
fn a_fill_over_the_limit_is_refused_with_a_typed_error_and_changes_nothing() {
    let mut book = Workbook::new_empty().unwrap();
    book.set_input(SHEET, pos("A1"), "1").unwrap();
    let target = Range::new(pos("A1"), CellPos::new(RowIdx::LAST, ColIdx::clamped(0)));
    let refused = book.extend(SHEET, range("A1:A1"), target, FillMode::Auto);
    assert!(matches!(refused, Err(EngineError::FillTooManyCells)));
    assert_eq!(inputs(&book, 'A', 1..=2), ["1", ""]);
    book.undo().unwrap();
    assert_eq!(inputs(&book, 'A', 1..=1), [""]);
}

fn snapshot(book: &Workbook) -> Vec<String> {
    (1..=40)
        .flat_map(|number| (0..3).map(move |col| CellPos::new(row(number), ColIdx::clamped(col))))
        .map(|at| format!("{}|{:?}", book.input(SHEET, at), book.cell(SHEET, at)))
        .collect()
}

fn cell_text() -> impl Strategy<Value = String> {
    prop_oneof![
        Just(String::new()),
        (-20i32..20).prop_map(|n| n.to_string()),
        "[a-z]{1,3}",
        (1u32..9).prop_map(|n| format!("Item {n}")),
        Just("3/15/2024".to_string()),
        Just("=A1+1".to_string()),
    ]
}

fn any_mode() -> impl Strategy<Value = FillMode> {
    prop::sample::select(vec![FillMode::Auto, FillMode::Copy, FillMode::Series])
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 64, ..ProptestConfig::default() })]

    #[test]
    fn a_double_click_fill_then_undo_leaves_the_sheet_as_before(
        neighbour in prop::collection::vec(cell_text(), 1..25),
        fill_column in prop::collection::vec(cell_text(), 1..25),
        first in 1u32..6,
        height in 1u32..3,
        mode in any_mode(),
    ) {
        let mut book = Workbook::new_empty().unwrap();
        book.set_inputs(SHEET, pos("A1"), &column_of(neighbour)).unwrap();
        book.set_inputs(SHEET, pos("B1"), &column_of(fill_column)).unwrap();
        let before = snapshot(&book);
        let source = Range::new(
            CellPos::new(row(first), ColIdx::clamped(1)),
            CellPos::new(row(first + height - 1), ColIdx::clamped(1)),
        );
        let filled = book.fill_down_to_data(SHEET, source, mode).unwrap();
        if filled == FilledDown::Nothing {
            prop_assert_eq!(snapshot(&book), before);
        } else {
            let after = snapshot(&book);
            book.undo().unwrap();
            prop_assert_eq!(snapshot(&book), before);
            book.redo().unwrap();
            prop_assert_eq!(snapshot(&book), after);
        }
    }
}

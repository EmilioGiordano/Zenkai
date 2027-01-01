use zenkai_engine::{Engine, FillMode, Workbook};
use zenkai_types::{
    BorderPreset, CellPos, CellView, ColIdx, Range, Rgb, RowIdx, SheetId, StyleChange,
};

const SHEET: SheetId = SheetId(0);

fn pos(row: i64, col: i64) -> CellPos {
    CellPos::new(RowIdx::clamped(row), ColIdx::clamped(col))
}

fn rows(cells: &[&[&str]]) -> Vec<Vec<String>> {
    cells
        .iter()
        .map(|row| row.iter().map(ToString::to_string).collect())
        .collect()
}

fn row_inputs(book: &Workbook, row: i64, cols: i64) -> Vec<String> {
    (0..cols)
        .map(|col| book.input(SHEET, pos(row, col)))
        .collect()
}

fn column_inputs(book: &Workbook, col: i64, count: i64) -> Vec<String> {
    (0..count)
        .map(|row| book.input(SHEET, pos(row, col)))
        .collect()
}

#[test]
fn extend_right_continues_a_number_trend_across_a_row() {
    let mut book = Workbook::new_empty().unwrap();
    book.set_inputs(SHEET, pos(0, 0), &rows(&[&["1", "3"]]))
        .unwrap();
    let source = Range::new(pos(0, 0), pos(0, 1));
    book.extend(
        SHEET,
        source,
        Range::new(pos(0, 0), pos(0, 4)),
        FillMode::Auto,
    )
    .unwrap();
    assert_eq!(row_inputs(&book, 0, 5), ["1", "3", "5", "7", "9"]);
}

#[test]
fn extend_right_undoes_in_one_step() {
    let mut book = Workbook::new_empty().unwrap();
    book.set_inputs(SHEET, pos(0, 0), &rows(&[&["1", "3"]]))
        .unwrap();
    let source = Range::new(pos(0, 0), pos(0, 1));
    book.extend(
        SHEET,
        source,
        Range::new(pos(0, 0), pos(0, 4)),
        FillMode::Auto,
    )
    .unwrap();
    book.undo().unwrap();
    assert_eq!(row_inputs(&book, 0, 5), ["1", "3", "", "", ""]);
}

#[test]
fn extend_right_counts_up_numbered_text() {
    let mut book = Workbook::new_empty().unwrap();
    book.set_inputs(SHEET, pos(0, 0), &rows(&[&["Item 1", "Item 2"]]))
        .unwrap();
    let source = Range::new(pos(0, 0), pos(0, 1));
    book.extend(
        SHEET,
        source,
        Range::new(pos(0, 0), pos(0, 3)),
        FillMode::Auto,
    )
    .unwrap();
    assert_eq!(
        row_inputs(&book, 0, 4),
        ["Item 1", "Item 2", "Item 3", "Item 4"]
    );
}

#[test]
fn extend_down_keeps_zero_padding_of_numbered_text() {
    let mut book = Workbook::new_empty().unwrap();
    book.set_inputs(SHEET, pos(0, 0), &rows(&[&["Q08"], &["Q09"]]))
        .unwrap();
    let source = Range::new(pos(0, 0), pos(1, 0));
    book.extend(
        SHEET,
        source,
        Range::new(pos(0, 0), pos(3, 0)),
        FillMode::Auto,
    )
    .unwrap();
    assert_eq!(column_inputs(&book, 0, 4), ["Q08", "Q09", "Q10", "Q11"]);
}

#[test]
fn extend_repeats_plain_text_with_different_prefixes() {
    let mut book = Workbook::new_empty().unwrap();
    book.set_inputs(SHEET, pos(0, 0), &rows(&[&["a1", "b2"]]))
        .unwrap();
    let source = Range::new(pos(0, 0), pos(0, 1));
    book.extend(
        SHEET,
        source,
        Range::new(pos(0, 0), pos(0, 3)),
        FillMode::Auto,
    )
    .unwrap();
    assert_eq!(row_inputs(&book, 0, 4), ["a1", "b2", "a1", "b2"]);
}

#[test]
fn extend_to_a_target_inside_the_source_changes_nothing() {
    let mut book = Workbook::new_empty().unwrap();
    book.set_inputs(SHEET, pos(1, 1), &rows(&[&["1", "2"]]))
        .unwrap();
    let source = Range::new(pos(1, 1), pos(1, 2));
    for target in [source, Range::single(pos(1, 1))] {
        book.extend(SHEET, source, target, FillMode::Auto).unwrap();
    }
    assert_eq!(row_inputs(&book, 0, 3), ["", "", ""]);
    assert_eq!(row_inputs(&book, 1, 4), ["", "1", "2", ""]);
}

#[test]
fn extend_to_a_target_above_the_source_fills_up() {
    let mut book = Workbook::new_empty().unwrap();
    book.set_inputs(SHEET, pos(1, 1), &rows(&[&["1", "2"]]))
        .unwrap();
    let source = Range::new(pos(1, 1), pos(1, 2));
    book.extend(
        SHEET,
        source,
        Range::new(pos(0, 1), pos(1, 2)),
        FillMode::Auto,
    )
    .unwrap();
    assert_eq!(row_inputs(&book, 0, 3), ["", "1", "2"]);
}

#[test]
fn extend_to_a_target_left_of_the_source_fills_left() {
    let mut book = Workbook::new_empty().unwrap();
    book.set_inputs(SHEET, pos(1, 1), &rows(&[&["1", "2"]]))
        .unwrap();
    let source = Range::new(pos(1, 1), pos(1, 2));
    book.extend(
        SHEET,
        source,
        Range::new(pos(1, 0), pos(1, 2)),
        FillMode::Auto,
    )
    .unwrap();
    assert_eq!(row_inputs(&book, 1, 3), ["0", "1", "2"]);
    assert_eq!(row_inputs(&book, 0, 3), ["", "", ""]);
}

#[test]
fn sort_descending_puts_errors_bools_text_numbers_in_reverse_and_blanks_last() {
    let mut book = Workbook::new_empty().unwrap();
    let input = rows(&[&["3"], &["b"], &[""], &["=1/0"], &["=1=1"], &["1"], &["a"]]);
    book.set_inputs(SHEET, pos(0, 0), &input).unwrap();
    let range = Range::new(pos(0, 0), pos(6, 0));
    book.sort(SHEET, range, ColIdx::clamped(0), true).unwrap();
    assert_eq!(
        column_inputs(&book, 0, 7),
        ["=1/0", "=1=1", "b", "a", "3", "1", ""]
    );
}

#[test]
fn sort_ascending_keeps_blanks_last_and_errors_after_bools() {
    let mut book = Workbook::new_empty().unwrap();
    let input = rows(&[&[""], &["=1/0"], &["=1=1"], &["b"], &["2"]]);
    book.set_inputs(SHEET, pos(0, 0), &input).unwrap();
    let range = Range::new(pos(0, 0), pos(4, 0));
    book.sort(SHEET, range, ColIdx::clamped(0), false).unwrap();
    assert_eq!(column_inputs(&book, 0, 5), ["2", "b", "=1=1", "=1/0", ""]);
}

#[test]
fn sort_descending_keeps_equal_keys_in_their_original_order() {
    let mut book = Workbook::new_empty().unwrap();
    let input = rows(&[&["1", "first"], &["2", "x"], &["1", "second"]]);
    book.set_inputs(SHEET, pos(0, 0), &input).unwrap();
    let range = Range::new(pos(0, 0), pos(2, 1));
    book.sort(SHEET, range, ColIdx::clamped(0), true).unwrap();
    assert_eq!(column_inputs(&book, 1, 3), ["x", "first", "second"]);
}

#[test]
fn sort_by_a_column_of_blanks_leaves_the_range_untouched() {
    let mut book = Workbook::new_empty().unwrap();
    book.set_inputs(SHEET, pos(0, 0), &rows(&[&["", "z"], &["", "a"]]))
        .unwrap();
    let range = Range::new(pos(0, 0), pos(1, 1));
    book.sort(SHEET, range, ColIdx::clamped(0), true).unwrap();
    assert_eq!(column_inputs(&book, 1, 2), ["z", "a"]);
}

#[test]
fn sort_moves_a_dynamic_array_with_its_row_where_it_spills_again() {
    let mut book = Workbook::new_empty().unwrap();
    let input = rows(&[&["3", "=SEQUENCE(1,2)"], &["1", "x", "p"], &["2", "y", "q"]]);
    book.set_inputs(SHEET, pos(0, 0), &input).unwrap();
    let shown = |book: &Workbook, col: i64| -> Vec<String> {
        (0..3)
            .map(|row| book.cell(SHEET, pos(row, col)).text)
            .collect()
    };
    assert_eq!(shown(&book, 2), ["2", "p", "q"]);

    let range = Range::new(pos(0, 0), pos(2, 2));
    book.sort(SHEET, range, ColIdx::clamped(0), false).unwrap();
    assert_eq!(column_inputs(&book, 0, 3), ["1", "2", "3"]);
    assert_eq!(column_inputs(&book, 1, 3), ["x", "y", "=SEQUENCE(1,2)"]);
    assert_eq!(shown(&book, 2), ["p", "q", "2"]);

    book.undo().unwrap();
    assert_eq!(column_inputs(&book, 1, 3), ["=SEQUENCE(1,2)", "x", "y"]);
    assert_eq!(shown(&book, 2), ["2", "p", "q"]);
}

#[test]
fn sort_refuses_a_spill_reaching_in_from_a_row_that_stays_and_changes_nothing() {
    let mut book = Workbook::new_empty().unwrap();
    let input = rows(&[&["", "=SEQUENCE(3)"], &["2"], &["1"]]);
    book.set_inputs(SHEET, pos(0, 0), &input).unwrap();
    let range = Range::new(pos(1, 0), pos(2, 1));
    assert!(book.sort(SHEET, range, ColIdx::clamped(0), false).is_err());
    assert_eq!(column_inputs(&book, 0, 3), ["", "2", "1"]);
    assert_eq!(book.cell(SHEET, pos(2, 1)).text, "3");
}

// The top and bottom edges a cell shows include the neighbour's shared edge, which belongs to
// the row above or below and so changes when rows move.
fn own_edges(mut view: CellView, top: bool, bottom: bool) -> CellView {
    view.style.border_top = top;
    view.style.border_bottom = bottom;
    view
}

#[test]
fn sort_moves_dates_and_formats_with_their_row_and_undoes_in_one_step() {
    let mut book = Workbook::new_empty().unwrap();
    let input = rows(&[&["45361", "late"], &["45296", "early"], &["45342", "mid"]]);
    book.set_inputs(SHEET, pos(0, 0), &input).unwrap();
    for (row, format) in [(0, "yyyy-mm-dd"), (1, "dd/mm/yyyy"), (2, "m/d/yyyy")] {
        book.set_number_format(SHEET, Range::single(pos(row, 0)), format)
            .unwrap();
    }
    let styles = [
        (Range::single(pos(0, 0)), StyleChange::Bold(true)),
        (
            Range::single(pos(0, 0)),
            StyleChange::FontColor(Some(Rgb(0x112233))),
        ),
        (
            Range::single(pos(0, 0)),
            StyleChange::Borders(BorderPreset::All),
        ),
        (
            Range::new(pos(0, 0), pos(0, 1)),
            StyleChange::Fill(Some(Rgb(0xFF0000))),
        ),
        (Range::single(pos(1, 0)), StyleChange::Italic(true)),
        (
            Range::single(pos(1, 0)),
            StyleChange::Borders(BorderPreset::Bottom),
        ),
        (
            Range::new(pos(1, 0), pos(1, 1)),
            StyleChange::Fill(Some(Rgb(0x00FF00))),
        ),
        (
            Range::new(pos(2, 0), pos(2, 1)),
            StyleChange::Fill(Some(Rgb(0x0000FF))),
        ),
    ];
    for (range, change) in styles {
        book.apply_style(SHEET, range, change).unwrap();
    }
    let column = |book: &Workbook, col: i64| -> Vec<CellView> {
        (0..3).map(|row| book.cell(SHEET, pos(row, col))).collect()
    };
    let before_a = column(&book, 0);
    let before_b = column(&book, 1);
    assert_eq!(before_a[0].style.num_fmt, "yyyy-mm-dd");
    assert_ne!(before_a[0].text, "45361");
    // Early (italic, own bottom edge), mid (no edge of its own), late (all four edges).
    let expected_a = vec![
        own_edges(before_a[1].clone(), false, true),
        own_edges(before_a[2].clone(), true, true),
        own_edges(before_a[0].clone(), true, true),
    ];
    let expected_b = vec![
        before_b[1].clone(),
        before_b[2].clone(),
        before_b[0].clone(),
    ];

    let range = Range::new(pos(0, 0), pos(2, 1));
    book.sort(SHEET, range, ColIdx::clamped(0), false).unwrap();
    assert_eq!(column(&book, 0), expected_a);
    assert_eq!(column(&book, 1), expected_b);

    book.undo().unwrap();
    assert_eq!(column(&book, 0), before_a);
    assert_eq!(column(&book, 1), before_b);

    book.redo().unwrap();
    assert_eq!(column(&book, 0), expected_a);
    assert_eq!(column(&book, 1), expected_b);
}

#[test]
fn sort_leaves_a_text_header_above_numbers_in_place() {
    let mut book = Workbook::new_empty().unwrap();
    let input = rows(&[
        &["Name", "Amount"],
        &["Carol", "30"],
        &["Alice", "10"],
        &["Bob", "20"],
    ]);
    book.set_inputs(SHEET, pos(0, 0), &input).unwrap();
    let range = Range::new(pos(0, 0), pos(3, 1));

    book.sort(SHEET, range, ColIdx::clamped(1), false).unwrap();
    assert_eq!(
        column_inputs(&book, 0, 4),
        ["Name", "Alice", "Bob", "Carol"]
    );
    assert_eq!(column_inputs(&book, 1, 4), ["Amount", "10", "20", "30"]);

    book.sort(SHEET, range, ColIdx::clamped(0), true).unwrap();
    assert_eq!(
        column_inputs(&book, 0, 4),
        ["Name", "Carol", "Bob", "Alice"]
    );

    book.undo().unwrap();
    assert_eq!(
        column_inputs(&book, 0, 4),
        ["Name", "Alice", "Bob", "Carol"]
    );
}

#[test]
fn sort_leaves_a_bold_title_over_plain_text_in_place() {
    let mut book = Workbook::new_empty().unwrap();
    let input = rows(&[&["Title"], &["cherry"], &["apple"], &["banana"]]);
    book.set_inputs(SHEET, pos(0, 0), &input).unwrap();
    book.apply_style(SHEET, Range::single(pos(0, 0)), StyleChange::Bold(true))
        .unwrap();
    book.sort(
        SHEET,
        Range::new(pos(0, 0), pos(3, 0)),
        ColIdx::clamped(0),
        false,
    )
    .unwrap();
    assert_eq!(
        column_inputs(&book, 0, 4),
        ["Title", "apple", "banana", "cherry"]
    );
    assert!(book.cell(SHEET, pos(0, 0)).style.bold);
}

#[test]
fn sort_sorts_a_numeric_first_row_with_the_rest_and_its_formats() {
    let mut book = Workbook::new_empty().unwrap();
    let input = rows(&[&["30", "last"], &["10", "first"], &["20", "middle"]]);
    book.set_inputs(SHEET, pos(0, 0), &input).unwrap();
    book.apply_style(SHEET, Range::single(pos(0, 0)), StyleChange::Bold(true))
        .unwrap();
    book.apply_style(
        SHEET,
        Range::single(pos(0, 0)),
        StyleChange::Fill(Some(Rgb(0xFFE0B2))),
    )
    .unwrap();

    book.sort(
        SHEET,
        Range::new(pos(0, 0), pos(2, 1)),
        ColIdx::clamped(0),
        false,
    )
    .unwrap();
    assert_eq!(column_inputs(&book, 0, 3), ["10", "20", "30"]);
    assert_eq!(column_inputs(&book, 1, 3), ["first", "middle", "last"]);
    assert!(!book.cell(SHEET, pos(0, 0)).style.bold);
    assert!(book.cell(SHEET, pos(2, 0)).style.bold);
    assert_eq!(book.cell(SHEET, pos(2, 0)).style.fill, Some(Rgb(0xFFE0B2)));

    book.undo().unwrap();
    assert_eq!(column_inputs(&book, 0, 3), ["30", "10", "20"]);
    assert!(book.cell(SHEET, pos(0, 0)).style.bold);
}

// Measured in Excel 16: the second titles go with the texts, the first ones stay.
#[test]
fn a_sort_over_two_tables_keeps_the_titles_of_the_first_one() {
    let mut book = Workbook::new_empty().unwrap();
    let input = rows(&[
        &["Name", "Total"],
        &["c", "3"],
        &["a", "1"],
        &["", ""],
        &["City", "Sum"],
        &["z", "9"],
        &["y", "0"],
    ]);
    book.set_inputs(SHEET, pos(0, 0), &input).unwrap();
    let range = Range::new(pos(0, 0), pos(6, 1));
    book.sort(SHEET, range, ColIdx::clamped(1), false).unwrap();
    assert_eq!(
        column_inputs(&book, 0, 7),
        ["Name", "y", "a", "c", "z", "City", ""]
    );
    assert_eq!(
        column_inputs(&book, 1, 7),
        ["Total", "0", "1", "3", "9", "Sum", ""]
    );
}

#[test]
fn a_first_row_taken_for_a_header_stays_exactly_as_it_was() {
    let mut book = Workbook::new_empty().unwrap();
    let input = rows(&[&["zeta", "nine"], &["beta", "2"], &["alpha", "1"]]);
    book.set_inputs(SHEET, pos(0, 0), &input).unwrap();
    book.apply_style(
        SHEET,
        Range::new(pos(0, 0), pos(0, 1)),
        StyleChange::Bold(true),
    )
    .unwrap();
    let first_row = |book: &Workbook| -> Vec<(String, CellView)> {
        (0..2)
            .map(|col| {
                let at = pos(0, col);
                (book.input(SHEET, at), book.cell(SHEET, at))
            })
            .collect()
    };
    let before = first_row(&book);
    // A text row over a column of numbers reads as a header, as in Excel; it is left out
    // of the sort, never changed or lost.
    book.sort(
        SHEET,
        Range::new(pos(0, 0), pos(2, 1)),
        ColIdx::clamped(0),
        false,
    )
    .unwrap();
    assert_eq!(first_row(&book), before);
    assert_eq!(column_inputs(&book, 0, 3), ["zeta", "alpha", "beta"]);
    assert_eq!(column_inputs(&book, 1, 3), ["nine", "1", "2"]);
}

#[test]
fn a_refused_sort_keeps_the_ignored_number_text_errors() {
    let mut book = Workbook::new_empty().unwrap();
    let input = rows(&[&["Key", "=SEQUENCE(3)"], &["'2"], &["'1"]]);
    book.set_inputs(SHEET, pos(0, 0), &input).unwrap();
    let ignored = [pos(1, 0), pos(2, 0)];
    book.ignore_number_text(SHEET, &ignored, true).unwrap();
    let marks = |book: &Workbook| ignored.map(|at| book.number_text_ignored(SHEET, at));
    let inputs = column_inputs(&book, 0, 3);

    let range = Range::new(pos(1, 0), pos(2, 1));
    assert!(book.sort(SHEET, range, ColIdx::clamped(0), false).is_err());
    assert_eq!(marks(&book), [true, true]);

    book.toggle_auto_filter(SHEET, Range::new(pos(0, 0), pos(2, 1)))
        .unwrap();
    assert!(book.sort_filter(SHEET, ColIdx::clamped(0), false).is_err());
    assert_eq!(marks(&book), [true, true]);
    assert_eq!(column_inputs(&book, 0, 3), inputs);
}

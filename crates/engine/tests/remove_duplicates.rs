// Spec 362: Remove Duplicates keeps the first of each set of rows that show the same text in
// the chosen columns, ignoring case, moves the rest up within the range and is one undo step.
#![allow(clippy::unwrap_used)]

use std::time::{Duration, Instant};

use zenkai_engine::{Engine, EngineError, HeaderRow, RemovedRows, Workbook};
use zenkai_types::{CellPos, ColIdx, Range, RowIdx, SheetId, StyleChange};

const SHEET: SheetId = SheetId(0);

fn pos(row: i64, col: i64) -> CellPos {
    CellPos::new(RowIdx::clamped(row), ColIdx::clamped(col))
}

fn range(a1: &str) -> Range {
    Range::parse_a1(a1).unwrap()
}

fn col(letter: char) -> ColIdx {
    ColIdx::clamped(i64::from(u32::from(letter) - u32::from('A')))
}

// Typed cell by cell, so a leading apostrophe keeps a number as text.
fn typed(rows: &[&[&str]]) -> Workbook {
    let mut book = Workbook::new_empty().unwrap();
    for (row, values) in (0..).zip(rows) {
        for (column, value) in (0..).zip(values.iter()) {
            if !value.is_empty() {
                book.set_input(SHEET, pos(row, column), value).unwrap();
            }
        }
    }
    book
}

fn inputs(book: &Workbook, col: i64, rows: i64) -> Vec<String> {
    (0..rows)
        .map(|row| book.input(SHEET, pos(row, col)))
        .collect()
}

fn shown(book: &Workbook, col: i64, rows: i64) -> Vec<String> {
    (0..rows)
        .map(|row| book.cell(SHEET, pos(row, col)).text)
        .collect()
}

// Every input and view of the top left `rows` by `cols` cells, styles included.
fn snapshot(book: &Workbook, rows: i64, cols: i64) -> Vec<String> {
    (0..rows)
        .flat_map(|row| (0..cols).map(move |col| pos(row, col)))
        .map(|at| format!("{at}|{}|{:?}", book.input(SHEET, at), book.cell(SHEET, at)))
        .collect()
}

fn rows(removed: u32, remaining: u32, hidden_removed: u32) -> RemovedRows {
    RemovedRows {
        removed,
        remaining,
        hidden_removed,
    }
}

fn dedupe(book: &mut Workbook, target: &str, keys: &[char]) -> Result<RemovedRows, EngineError> {
    let keys: Vec<ColIdx> = keys.iter().map(|letter| col(*letter)).collect();
    book.remove_duplicate_rows(SHEET, range(target), HeaderRow::Absent, &keys)
}

#[test]
fn the_first_of_each_set_is_kept_and_the_rest_move_up_within_the_range() {
    let mut book = typed(&[
        &["Ana", "1", "left"],
        &["ana", "2"],
        &["Bo", "3"],
        &["ANA", "4"],
        &["", "below"],
    ]);
    let result = dedupe(&mut book, "A1:B4", &['A']).unwrap();
    assert_eq!(result, rows(2, 2, 0));
    assert_eq!(inputs(&book, 0, 5), ["Ana", "Bo", "", "", ""]);
    assert_eq!(inputs(&book, 1, 5), ["1", "3", "", "", "below"]);
    assert_eq!(book.input(SHEET, pos(0, 2)), "left");
}

#[test]
fn the_shown_value_decides_as_excel_documents() {
    let mut book = typed(&[
        &["0.123"],
        &["0.124"],
        &["2024-03-02"],
        &["2024-03-02"],
        &["1"],
        &["'1"],
        &["TRUE"],
        &["'TRUE"],
    ]);
    book.set_number_format(SHEET, range("A1:A2"), "0.00")
        .unwrap();
    book.set_number_format(SHEET, range("A4"), "d/m/yyyy")
        .unwrap();
    let result = dedupe(&mut book, "A1:A8", &['A']).unwrap();
    assert_eq!(result, rows(3, 5, 0));
    assert_eq!(
        shown(&book, 0, 6),
        ["0.12", "2024-03-02", "2/3/2024", "1", "TRUE", ""]
    );
}

#[test]
fn the_header_row_is_never_compared_nor_moved() {
    let mut book = typed(&[&["Name"], &["Name"], &["a"], &["a"]]);
    let result = book
        .remove_duplicate_rows(SHEET, range("A1:A4"), HeaderRow::Present, &[col('A')])
        .unwrap();
    assert_eq!(result, rows(1, 2, 0));
    assert_eq!(inputs(&book, 0, 4), ["Name", "Name", "a", ""]);
}

#[test]
fn formats_move_with_their_row_and_freed_rows_are_emptied_with_theirs() {
    let mut book = typed(&[&["a", "1"], &["a", "2"], &["b", "3"]]);
    book.apply_style(SHEET, range("B3"), StyleChange::Bold(true))
        .unwrap();
    book.apply_style(SHEET, range("A2"), StyleChange::Italic(true))
        .unwrap();
    dedupe(&mut book, "A1:B3", &['A']).unwrap();
    assert!(book.cell(SHEET, pos(1, 1)).style.bold);
    assert!(!book.cell(SHEET, pos(1, 0)).style.italic);
    assert_eq!(book.cell(SHEET, pos(2, 0)), book.cell(SHEET, pos(9, 9)));
    assert_eq!(book.cell(SHEET, pos(2, 1)), book.cell(SHEET, pos(9, 9)));
}

#[test]
fn moved_formulas_follow_their_row_and_outside_references_keep_their_address() {
    let mut book = typed(&[
        &["a", "1", "=B1*10", "", "=C3"],
        &["a", "2", "=B2*10"],
        &["b", "3", "=B3*10"],
    ]);
    dedupe(&mut book, "A1:C3", &['A']).unwrap();
    assert_eq!(inputs(&book, 2, 3), ["=B1*10", "=B2*10", ""]);
    assert_eq!(shown(&book, 2, 3), ["10", "30", ""]);
    assert_eq!(book.input(SHEET, pos(0, 4)), "=C3");
    assert_eq!(book.cell(SHEET, pos(0, 4)).text, "0");
}

#[test]
fn hidden_rows_are_compared_compacted_and_counted() {
    let mut book = typed(&[&["a", "1"], &["a", "2"], &["b", "3"], &["b", "4"]]);
    book.set_rows_hidden(SHEET, range("A2:A3"), true).unwrap();
    let result = dedupe(&mut book, "A1:B4", &['A']).unwrap();
    assert_eq!(result, rows(2, 2, 1));
    assert_eq!(inputs(&book, 1, 4), ["1", "3", "", ""]);
}

#[test]
fn one_undo_restores_the_range_exactly_and_redo_removes_again() {
    let mut book = typed(&[
        &["a", "1", "=B1*10", "x"],
        &["A", "2", "=SUM(B$1:B2)", "y"],
        &["b", "3", "=C2&\"!\"", "z"],
        &["a", "", "", "w"],
        &["c", "5", "=NA()", "v"],
    ]);
    book.set_number_format(SHEET, range("B2:B3"), "0.0")
        .unwrap();
    book.apply_style(
        SHEET,
        range("C4"),
        StyleChange::Fill(Some(zenkai_types::Rgb(0xFF0000))),
    )
    .unwrap();
    let before = snapshot(&book, 8, 6);
    dedupe(&mut book, "A1:C5", &['A']).unwrap();
    let after = snapshot(&book, 8, 6);
    assert_ne!(after, before);
    book.undo().unwrap();
    assert_eq!(snapshot(&book, 8, 6), before);
    book.redo().unwrap();
    assert_eq!(snapshot(&book, 8, 6), after);
    // The freed rows are blank and match each other, so the second run covers the kept rows.
    assert_eq!(dedupe(&mut book, "A1:C3", &['A']).unwrap(), rows(0, 3, 0));
}

#[test]
fn nothing_found_writes_nothing_and_adds_no_undo_step() {
    let mut book = Workbook::new_empty().unwrap();
    let column: Vec<Vec<String>> = ["a", "b", "c"].map(|v| vec![v.to_string()]).into();
    book.set_inputs(SHEET, pos(0, 0), &column).unwrap();
    let before = snapshot(&book, 4, 2);
    let moved = book.format_edits().moved;
    assert_eq!(dedupe(&mut book, "A1:A3", &['A']).unwrap(), rows(0, 3, 0));
    assert_eq!(snapshot(&book, 4, 2), before);
    assert_eq!(book.format_edits().moved, moved);
    book.undo().unwrap();
    assert_eq!(inputs(&book, 0, 3), ["", "", ""]);
}

// Each refusal changes nothing and leaves no undo step: the undo after them takes back the
// typing instead.
#[test]
fn no_column_a_column_outside_the_range_or_an_unknown_sheet_is_refused() {
    let mut book = typed(&[&["a"], &["a"]]);
    let before = snapshot(&book, 6, 4);
    let refused = book.remove_duplicate_rows(SHEET, range("A1:A2"), HeaderRow::Absent, &[]);
    assert!(matches!(refused, Err(EngineError::NoKeyColumns)));
    let refused = dedupe(&mut book, "A1:A2", &['C']);
    assert!(matches!(
        refused,
        Err(EngineError::KeyColumnOutside(column)) if column == col('C')
    ));
    let keys = [col('A')];
    let refused = book.remove_duplicate_rows(SheetId(4), range("A1:A2"), HeaderRow::Absent, &keys);
    assert!(matches!(
        refused,
        Err(EngineError::UnknownSheet(SheetId(4)))
    ));
    assert_eq!(snapshot(&book, 6, 4), before);
    book.undo().unwrap();
    assert_eq!(inputs(&book, 0, 2), ["a", ""]);
}

// Twenty key columns over a million and one rows is twenty key cells past the budget.
#[test]
fn more_key_cells_than_the_budget_are_refused_and_nothing_changes() {
    let mut book = typed(&[&["a"], &["a"]]);
    let before = snapshot(&book, 6, 4);
    let keys: Vec<ColIdx> = (0..20).map(ColIdx::clamped).collect();
    let target = Range::new(pos(0, 0), pos(1_000_000, 19));
    let refused = book.remove_duplicate_rows(SHEET, target, HeaderRow::Absent, &keys);
    assert!(matches!(refused, Err(EngineError::DuplicateKeysTooLarge)));
    assert_eq!(snapshot(&book, 6, 4), before);
    book.undo().unwrap();
    assert_eq!(inputs(&book, 0, 2), ["a", ""]);
}

#[test]
fn merged_cells_are_refused_naming_the_first_merge() {
    let mut source = rust_xlsxwriter::Workbook::new();
    let sheet = source.add_worksheet();
    sheet.write_string(0, 0, "a").unwrap();
    sheet.write_string(1, 0, "a").unwrap();
    sheet
        .merge_range(3, 0, 3, 1, "later", &rust_xlsxwriter::Format::new())
        .unwrap();
    sheet
        .merge_range(2, 0, 2, 1, "merged", &rust_xlsxwriter::Format::new())
        .unwrap();
    let mut book = Workbook::from_xlsx_bytes(&source.save_to_buffer().unwrap(), "m").unwrap();
    let before = snapshot(&book, 6, 4);
    let refused = dedupe(&mut book, "A1:B4", &['A']);
    assert!(matches!(
        refused,
        Err(EngineError::MergedCells(merge)) if merge == range("A3:B3")
    ));
    assert_eq!(snapshot(&book, 6, 4), before);
}

#[test]
fn an_array_that_would_be_split_is_refused() {
    let mut book = typed(&[&["a"], &["a"], &["b", "=SEQUENCE(2)"], &["c"]]);
    let before = snapshot(&book, 6, 4);
    let refused = dedupe(&mut book, "A1:B4", &['A']);
    assert!(matches!(
        refused,
        Err(EngineError::ArrayInRange(array)) if array == range("B3:B4")
    ));
    assert_eq!(snapshot(&book, 6, 4), before);
    book.undo().unwrap();
    assert_eq!(inputs(&book, 0, 4), ["a", "a", "b", ""]);
}

#[test]
fn the_edit_is_logged_and_counted_as_cells_moved() {
    let mut book = typed(&[&["a"], &["a"], &["b"]]);
    let seen = book.format_edits();
    dedupe(&mut book, "A1:A3", &['A']).unwrap();
    assert_eq!(book.format_edits().moved, seen.moved + 1);
    let changes = book.changes_since(seen.seq).unwrap();
    assert!(!changes.is_empty());
}

// The task's done condition: a thousand rows with repeated keys, formats and formulas, against
// a plain quadratic reference, and one undo giving the table back.
#[test]
fn a_thousand_row_table_matches_a_naive_reference_and_undoes_exactly() {
    let mut book = Workbook::new_empty().unwrap();
    let table: Vec<Vec<String>> = (0..1000u32)
        .map(|row| {
            let key = if row % 5 == 0 {
                format!("Key{}", row % 37)
            } else {
                format!("key{}", row % 37)
            };
            let region = ["north", "south", "east"][(row % 3) as usize].to_string();
            vec![key, region, row.to_string(), format!("=C{}*2", row + 1)]
        })
        .collect();
    book.set_inputs(SHEET, pos(0, 0), &table).unwrap();
    book.apply_style(SHEET, range("C1:C1000"), StyleChange::Bold(true))
        .unwrap();
    book.apply_style(SHEET, range("C500:C1000"), StyleChange::Bold(false))
        .unwrap();
    let before = snapshot(&book, 1002, 5);
    let styles: Vec<_> = (0..1000)
        .map(|row| book.cell(SHEET, pos(row, 2)).style)
        .collect();
    let mut survivors: Vec<usize> = Vec::new();
    for (index, row) in table.iter().enumerate() {
        let key = (row[0].to_lowercase(), row[1].clone());
        if !survivors
            .iter()
            .any(|kept| (table[*kept][0].to_lowercase(), table[*kept][1].clone()) == key)
        {
            survivors.push(index);
        }
    }
    let result = dedupe(&mut book, "A1:D1000", &['A', 'B']).unwrap();
    assert_eq!(result.removed as usize, 1000 - survivors.len());
    assert_eq!(result.remaining as usize, survivors.len());
    for (at, kept) in survivors.iter().enumerate() {
        let row = at as i64;
        for column in 0..3 {
            assert_eq!(
                book.input(SHEET, pos(row, column)),
                table[*kept][column as usize]
            );
        }
        assert_eq!(book.cell(SHEET, pos(row, 2)).style, styles[*kept]);
        assert_eq!(book.input(SHEET, pos(row, 3)), format!("=C{}*2", row + 1));
        assert_eq!(book.cell(SHEET, pos(row, 3)).text, (kept * 2).to_string());
    }
    for row in survivors.len() as i64..1000 {
        for column in 0..4 {
            assert_eq!(
                book.cell(SHEET, pos(row, column)),
                book.cell(SHEET, pos(1001, 4))
            );
        }
    }
    book.undo().unwrap();
    assert_eq!(snapshot(&book, 1002, 5), before);
}

#[test]
#[ignore = "timing; run in release: cargo test --release -p zenkai-engine --test remove_duplicates -- --ignored"]
fn a_million_rows_by_six_columns_well_under_ten_seconds() {
    let mut book = Workbook::new_empty().unwrap();
    let table: Vec<Vec<String>> = (0..1_000_000u32)
        .map(|row| {
            let kind = row % 250_000;
            (1..=6).map(|column| (kind * column).to_string()).collect()
        })
        .collect();
    book.set_inputs(SHEET, pos(0, 0), &table).unwrap();
    drop(table);
    let keys: Vec<ColIdx> = (0..6).map(ColIdx::clamped).collect();
    let started = Instant::now();
    let result = book
        .remove_duplicate_rows(SHEET, range("A1:F1000000"), HeaderRow::Absent, &keys)
        .unwrap();
    let elapsed = started.elapsed();
    assert_eq!(result, rows(750_000, 250_000, 0));
    assert_eq!(
        book.input(SHEET, pos(249_999, 5)),
        (249_999u32 * 6).to_string()
    );
    assert_eq!(book.input(SHEET, pos(250_000, 0)), "");
    assert!(elapsed < Duration::from_secs(10), "took {elapsed:?}");
}

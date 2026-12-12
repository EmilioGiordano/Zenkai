// Issue 422, part 1: numbers stored as text are flagged, convert in one undo step,
// and ignores persist in ignoredErrors or last only for the session.
#![allow(clippy::unwrap_used)]

use std::sync::atomic::AtomicBool;

use zenkai_engine::{Engine, EngineError, FillMode, HeaderRow, Workbook, open_xlsx};
use zenkai_types::{CellPos, ColIdx, Range, RowIdx, SheetId, ShownValues};

const SHEET: SheetId = SheetId(0);

fn pos(row: i64, col: i64) -> CellPos {
    CellPos::new(RowIdx::clamped(row), ColIdx::clamped(col))
}

fn range(a1: &str) -> Range {
    Range::parse_a1(a1).unwrap()
}

fn text_rows(rows: &[&[&str]]) -> Workbook {
    let owned: Vec<Vec<String>> = rows
        .iter()
        .map(|row| row.iter().map(|cell| cell.to_string()).collect())
        .collect();
    Workbook::from_inputs_with_text(&owned, |_| true).unwrap()
}

// Through the app's open path: `from_xlsx_bytes` reads no sheet elements, ignoredErrors
// among them.
fn saved_and_reopened(book: &Workbook) -> Workbook {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("book.xlsx");
    std::fs::write(&path, book.to_xlsx().unwrap()).unwrap();
    open_xlsx(&path).unwrap().workbook
}

fn flags(book: &Workbook, cells: &[&str]) -> Vec<bool> {
    cells
        .iter()
        .map(|cell| {
            let at = CellPos::parse_a1(cell).unwrap();
            book.number_text_flag(SHEET, at)
        })
        .collect()
}

#[test]
fn a_csv_column_of_text_numbers_is_flagged_and_sums_after_convert() {
    let mut book = text_rows(&[
        &["Item", "Qty"],
        &["Apples", "49"],
        &["Pears", "30"],
        &["Plums", "12"],
        &["Figs", "8"],
        &["Limes", "21"],
        &["Total", ""],
    ]);
    assert_eq!(
        flags(&book, &["B2", "B3", "B4", "B5", "B6"]),
        [true, true, true, true, true]
    );
    assert!(!book.number_text_flag(SHEET, pos(0, 1)));
    let outcome = book.convert_number_text(SHEET, range("B2:B6")).unwrap();
    assert_eq!(outcome.converted, 5);
    assert_eq!(outcome.skipped(), 0);
    book.set_number_format(SHEET, range("B7"), "General")
        .unwrap();
    book.set_input(SHEET, pos(6, 1), "=SUM(B2:B6)").unwrap();
    assert_eq!(book.cell(SHEET, pos(6, 1)).number, Some(120.0));
    assert_eq!(
        flags(&book, &["B2", "B3", "B4", "B5", "B6"]),
        [false, false, false, false, false]
    );
}

#[test]
fn the_criteria_table_flags_and_converts() {
    let mut book = text_rows(&[
        &["49", " 30 ", "1,234.50", "$1,200", "12%", "-5", "+5", "1E3"],
        &[
            "0049",
            "12345678901234567",
            "1.234",
            "1,234",
            "12 apples",
            "2024-03-02",
            "not-a-number",
            "",
        ],
    ]);
    assert_eq!(
        flags(
            &book,
            &[
                "A1", "B1", "C1", "D1", "E1", "F1", "G1", "H1", "A2", "B2", "C2", "D2", "E2", "F2",
                "G2", "H2",
            ],
        ),
        [
            true, true, true, true, true, true, true, true, true, true, true, true, false, false,
            false, false,
        ]
    );
    let outcome = book.convert_number_text(SHEET, range("A1:H2")).unwrap();
    assert_eq!(outcome.converted, 8);
    assert_eq!(outcome.kept_zeros, 1);
    assert_eq!(outcome.kept_long, 1);
    assert_eq!(outcome.ambiguous, 2);
}

#[test]
fn apostrophe_prefixed_text_is_flagged() {
    let mut book = Workbook::new_empty().unwrap();
    book.set_input(SHEET, pos(0, 0), "'12").unwrap();
    assert!(book.number_text_flag(SHEET, pos(0, 0)));
    book.convert_number_text(SHEET, range("A1")).unwrap();
    assert_eq!(book.cell(SHEET, pos(0, 0)).number, Some(12.0));
    assert!(!book.number_text_flag(SHEET, pos(0, 0)));
}

#[test]
fn parenthesized_negatives_convert() {
    let mut book = text_rows(&[&["(120)", "(8)"]]);
    let outcome = book.convert_number_text(SHEET, range("A1:B1")).unwrap();
    assert_eq!(outcome.converted, 2);
    assert_eq!(book.cell(SHEET, pos(0, 0)).number, Some(-120.0));
}

#[test]
fn a_sign_before_or_after_the_currency_converts_to_a_negative() {
    let mut book = text_rows(&[&["$-345", "-$100", "-$1E3"]]);
    let outcome = book.convert_number_text(SHEET, range("A1:C1")).unwrap();
    assert_eq!(outcome.converted, 3);
    assert_eq!(book.cell(SHEET, pos(0, 2)).number, Some(-1000.0));
    assert_eq!(book.cell(SHEET, pos(0, 0)).number, Some(-345.0));
    assert_eq!(book.cell(SHEET, pos(0, 1)).number, Some(-100.0));
}

#[test]
fn currency_and_percent_text_converts_to_its_value() {
    let mut book = text_rows(&[&["$1,200", "12%", "101.348 €", "-5€", "$12%"]]);
    assert_eq!(
        flags(&book, &["A1", "B1", "C1", "D1", "E1"]),
        [true, true, true, true, false]
    );
    let outcome = book.convert_number_text(SHEET, range("A1:E1")).unwrap();
    assert_eq!(outcome.converted, 4);
    assert_eq!(outcome.skipped(), 0);
    let numbers: Vec<Option<f64>> = (0..5)
        .map(|col| book.cell(SHEET, pos(0, col)).number)
        .collect();
    assert_eq!(
        numbers,
        [Some(1200.0), Some(0.12), Some(101.348), Some(-5.0), None]
    );
}

#[test]
fn convert_skips_merged_cells_and_counts_them() {
    let mut source = rust_xlsxwriter::Workbook::new();
    let sheet = source.add_worksheet();
    sheet
        .merge_range(1, 1, 2, 2, "49", &rust_xlsxwriter::Format::new())
        .unwrap();
    sheet.write_string(3, 1, "30").unwrap();
    let bytes = source.save_to_buffer().unwrap();
    let mut book = Workbook::from_xlsx_bytes(&bytes, "merged").unwrap();
    assert!(book.number_text_flag(SHEET, pos(1, 1)));
    let outcome = book.convert_number_text(SHEET, range("B2:B4")).unwrap();
    assert_eq!(outcome.merged, 1);
    assert_eq!(outcome.converted, 1);
    assert!(book.number_text_flag(SHEET, pos(1, 1)));
    assert!(!book.number_text_flag(SHEET, pos(3, 1)));
}

#[test]
fn convert_is_one_undo_step_that_restores_everything() {
    let mut book = text_rows(&[&["49", "0049", "$1,200", "12%"]]);
    let before: Vec<String> = ["A1", "B1", "C1", "D1"]
        .iter()
        .map(|cell| {
            let at = CellPos::parse_a1(cell).unwrap();
            format!("{at}|{}|{:?}", book.input(SHEET, at), book.cell(SHEET, at))
        })
        .collect();
    book.convert_number_text(SHEET, range("A1:D1")).unwrap();
    assert_eq!(book.cell(SHEET, pos(0, 0)).number, Some(49.0));
    book.undo().unwrap();
    let after: Vec<String> = ["A1", "B1", "C1", "D1"]
        .iter()
        .map(|cell| {
            let at = CellPos::parse_a1(cell).unwrap();
            format!("{at}|{}|{:?}", book.input(SHEET, at), book.cell(SHEET, at))
        })
        .collect();
    assert_eq!(before, after);
}

#[test]
fn persistent_ignores_round_trip_through_xlsx() {
    let mut book = text_rows(&[&["49", "30"]]);
    assert_eq!(
        book.ignore_number_text(SHEET, &[pos(0, 0)], true).unwrap(),
        1
    );
    assert!(!book.number_text_flag(SHEET, pos(0, 0)));
    assert!(book.number_text_ignored(SHEET, pos(0, 0)));
    assert!(book.number_text_flag(SHEET, pos(0, 1)));
    let reopened = saved_and_reopened(&book);
    assert!(!reopened.number_text_flag(SHEET, pos(0, 0)));
    assert!(reopened.number_text_flag(SHEET, pos(0, 1)));
}

#[test]
fn ignores_follow_their_cells_through_inserts_and_deletes() {
    let mut book = text_rows(&[&["1", "2"], &["3", "4"], &["5", "6"]]);
    book.ignore_number_text(SHEET, &[pos(0, 0), pos(2, 1)], true)
        .unwrap();
    book.insert_rows(SHEET, RowIdx::clamped(1), 2).unwrap();
    assert_eq!(
        flags(&book, &["A1", "B1", "A4", "A5", "B5"]),
        [false, true, true, true, false]
    );
    book.insert_columns(SHEET, ColIdx::clamped(0), 1).unwrap();
    assert_eq!(flags(&book, &["B1", "C1", "C5"]), [false, true, false]);
    book.delete_rows(SHEET, RowIdx::clamped(0), 1).unwrap();
    assert_eq!(flags(&book, &["B3", "C4"]), [true, false]);
    let reopened = saved_and_reopened(&book);
    assert_eq!(flags(&reopened, &["B3", "B4", "C4"]), [true, true, false]);
    book.undo().unwrap();
    assert_eq!(flags(&book, &["B1", "C1", "C5"]), [false, true, false]);
    let reopened = saved_and_reopened(&book);
    assert_eq!(flags(&reopened, &["B1", "C1", "C5"]), [false, true, false]);
}

// Insert and Delete over several whole rows or columns move each run inside one step, after
// an earlier edit so the step does not start from an empty history.
#[test]
fn ignores_moved_by_several_moves_of_one_step_are_undone_and_redone_together() {
    let mut book = text_rows(&[&["1", "2"], &["3", "4"], &["5", "6"]]);
    book.set_input(SHEET, pos(5, 3), "x").unwrap();
    book.ignore_number_text(SHEET, &[pos(0, 0), pos(2, 1)], true)
        .unwrap();
    let in_one_step = |book: &mut Workbook| {
        book.as_one_undo_step(|book| {
            book.insert_rows(SHEET, RowIdx::clamped(2), 1)?;
            book.insert_rows(SHEET, RowIdx::clamped(1), 1)
        })
    };
    in_one_step(&mut book).unwrap();
    assert_eq!(flags(&book, &["A1", "A3", "B5"]), [false, true, false]);
    book.undo().unwrap();
    assert_eq!(flags(&book, &["A1", "A2", "B3"]), [false, true, false]);
    book.redo().unwrap();
    assert_eq!(flags(&book, &["A1", "A3", "B5"]), [false, true, false]);
    book.undo().unwrap();
    let reopened = saved_and_reopened(&book);
    assert_eq!(flags(&reopened, &["A1", "A2", "B3"]), [false, true, false]);
}

#[test]
fn a_step_whose_later_move_fails_takes_back_the_ignores_its_first_move_shifted() {
    let mut book = text_rows(&[&["1", "2"], &["3", "4"], &["5", "6"]]);
    book.set_input(SHEET, pos(5, 3), "x").unwrap();
    book.ignore_number_text(SHEET, &[pos(2, 1)], true).unwrap();
    let depth = book.undo_depth();
    let moved = book.as_one_undo_step(|book| {
        book.insert_rows(SHEET, RowIdx::clamped(1), 1)?;
        book.insert_rows(SHEET, RowIdx::clamped(0), 1_048_576)
    });
    assert!(moved.is_err());
    book.take_back_past(depth).unwrap();
    assert_eq!(book.undo_depth(), depth);
    assert_eq!(flags(&book, &["A2", "B3"]), [true, false]);
    let reopened = saved_and_reopened(&book);
    assert_eq!(flags(&reopened, &["A2", "B3"]), [true, false]);
}

#[test]
fn ignores_of_the_session_follow_their_cells_too() {
    let mut book = text_rows(&[&["1"], &["2"]]);
    book.ignore_number_text(SHEET, &[pos(1, 0)], false).unwrap();
    book.delete_rows(SHEET, RowIdx::clamped(0), 1).unwrap();
    assert!(book.number_text_ignored(SHEET, pos(0, 0)));
    book.undo().unwrap();
    assert_eq!(flags(&book, &["A1", "A2"]), [true, false]);
}

#[test]
fn a_book_that_hibernated_undoes_its_moved_ignores() {
    let dir = tempfile::tempdir().unwrap();
    let dump = dir.path().join("dump");
    let mut book = text_rows(&[&["1"], &["2"]]);
    book.ignore_number_text(SHEET, &[pos(1, 0)], true).unwrap();
    book.delete_rows(SHEET, RowIdx::clamped(0), 1).unwrap();
    let kept = book.hibernate(&dump).unwrap();
    let mut book = Workbook::wake(&dump, &kept).unwrap();
    assert_eq!(flags(&book, &["A1"]), [false]);
    book.undo().unwrap();
    assert_eq!(flags(&book, &["A1", "A2"]), [true, false]);
    book.undo().unwrap();
    assert_eq!(flags(&book, &["A1", "A2"]), [true, true]);
}

#[test]
fn a_deleted_sheet_comes_back_with_its_ignores_and_leaves_none_to_the_next() {
    let mut book = text_rows(&[&["1"]]);
    let second = book.add_sheet().unwrap();
    book.set_input(second, pos(0, 0), "'5").unwrap();
    book.set_input(second, pos(1, 0), "'6").unwrap();
    book.ignore_number_text(second, &[pos(0, 0)], true).unwrap();
    book.ignore_number_text(second, &[pos(1, 0)], false)
        .unwrap();
    let ignored =
        |book: &Workbook| [pos(0, 0), pos(1, 0)].map(|at| book.number_text_ignored(second, at));
    book.delete_sheet(second).unwrap();
    book.undo().unwrap();
    assert_eq!(ignored(&book), [true, true]);
    assert_eq!(ignored(&saved_and_reopened(&book)), [true, false]);
    book.redo().unwrap();
    assert_eq!(book.add_sheet().unwrap(), second);
    book.set_input(second, pos(0, 0), "'7").unwrap();
    assert_eq!(ignored(&book), [false, false]);
    assert_eq!(ignored(&saved_and_reopened(&book)), [false, false]);
    book.undo().unwrap();
    book.undo().unwrap();
    book.undo().unwrap();
    assert_eq!(ignored(&book), [true, true]);
    assert_eq!(ignored(&saved_and_reopened(&book)), [true, false]);
}

#[test]
fn replacing_ignored_cells_reflags_each_of_them() {
    let mut book = text_rows(&[&["1"], &["2"], &["3"]]);
    book.ignore_number_text(SHEET, &[pos(0, 0), pos(1, 0), pos(2, 0)], true)
        .unwrap();
    let inputs = [(pos(0, 0), "7".to_string()), (pos(2, 0), "9".to_string())];
    book.set_scattered_inputs(SHEET, &inputs).unwrap();
    assert_eq!(flags(&book, &["A1", "A2", "A3"]), [true, false, true]);
    let reopened = saved_and_reopened(&book);
    assert_eq!(flags(&reopened, &["A1", "A2", "A3"]), [true, false, true]);
    book.undo().unwrap();
    assert_eq!(flags(&book, &["A1", "A2", "A3"]), [true, false, false]);
    book.undo().unwrap();
    assert_eq!(flags(&book, &["A1", "A2", "A3"]), [false, false, false]);
    book.redo().unwrap();
    assert_eq!(flags(&book, &["A1", "A2", "A3"]), [true, false, false]);
    let reopened = saved_and_reopened(&book);
    assert_eq!(flags(&reopened, &["A1", "A2", "A3"]), [true, false, false]);
}

#[test]
fn a_cancelled_scan_of_flagged_cells_stops_and_a_finished_one_ignores_in_one_step() {
    let mut book = text_rows(&[&["49", "apple"], &["007", "30"]]);
    let area = range("A1:B2");
    assert!(matches!(
        book.flagged_number_text(SHEET, area, &AtomicBool::new(true)),
        Err(EngineError::Cancelled)
    ));
    let mut cells = book
        .flagged_number_text(SHEET, area, &AtomicBool::new(false))
        .unwrap();
    cells.sort_by_key(|at| (at.row, at.col));
    assert_eq!(cells, [pos(0, 0), pos(1, 0), pos(1, 1)]);
    assert_eq!(book.ignore_number_text(SHEET, &cells, true).unwrap(), 3);
    assert_eq!(flags(&book, &["A1", "A2", "B2"]), [false; 3]);
    book.undo().unwrap();
    assert_eq!(flags(&book, &["A1", "A2", "B2"]), [true; 3]);
}

#[test]
fn ignore_is_one_undo_step() {
    let mut book = text_rows(&[&["49", "30"]]);
    book.ignore_number_text(SHEET, &[pos(0, 0), pos(0, 1)], true)
        .unwrap();
    assert!(!book.number_text_flag(SHEET, pos(0, 0)));
    book.undo().unwrap();
    assert!(book.number_text_flag(SHEET, pos(0, 0)));
    assert!(book.number_text_flag(SHEET, pos(0, 1)));
    book.redo().unwrap();
    assert!(!book.number_text_flag(SHEET, pos(0, 0)));
}

fn state(book: &Workbook) -> (bool, bool, String) {
    (
        book.number_text_flag(SHEET, pos(0, 0)),
        book.number_text_flag(SHEET, pos(0, 1)),
        book.input(SHEET, pos(1, 0)),
    )
}

fn ignore_then_edit_then_walk_the_history(persistent: bool) {
    let mut book = text_rows(&[&["49", "30"], &["x", "y"]]);
    let expected = |a1: bool, edited: &str| (a1, true, edited.to_string());
    book.ignore_number_text(SHEET, &[pos(0, 0)], persistent)
        .unwrap();
    book.set_input(SHEET, pos(1, 0), "z").unwrap();
    assert_eq!(state(&book), expected(false, "z"));
    book.undo().unwrap();
    assert_eq!(state(&book), expected(false, "x"));
    book.undo().unwrap();
    assert_eq!(state(&book), expected(true, "x"));
    book.redo().unwrap();
    assert_eq!(state(&book), expected(false, "x"));
    book.redo().unwrap();
    assert_eq!(state(&book), expected(false, "z"));
}

#[test]
fn undo_after_a_persistent_ignore_and_an_edit_goes_in_strict_order() {
    ignore_then_edit_then_walk_the_history(true);
}

#[test]
fn undo_after_a_session_ignore_and_an_edit_goes_in_strict_order() {
    ignore_then_edit_then_walk_the_history(false);
}

#[test]
fn an_edit_after_an_undone_ignore_drops_the_ignore_from_redo() {
    let mut book = text_rows(&[&["49"], &["x"]]);
    book.ignore_number_text(SHEET, &[pos(0, 0)], true).unwrap();
    book.undo().unwrap();
    book.set_input(SHEET, pos(1, 0), "z").unwrap();
    book.undo().unwrap();
    book.redo().unwrap();
    assert!(book.number_text_flag(SHEET, pos(0, 0)));
    assert_eq!(book.input(SHEET, pos(1, 0)), "z");
}

#[test]
fn an_ignore_after_an_undone_edit_leaves_nothing_to_redo() {
    let mut book = text_rows(&[&["49"], &["x"]]);
    book.set_input(SHEET, pos(1, 0), "z").unwrap();
    book.undo().unwrap();
    book.ignore_number_text(SHEET, &[pos(0, 0)], true).unwrap();
    book.redo().unwrap();
    assert_eq!(book.input(SHEET, pos(1, 0)), "x");
    assert!(!book.number_text_flag(SHEET, pos(0, 0)));
}

#[test]
fn session_ignores_are_not_saved() {
    let mut book = text_rows(&[&["49", "30"]]);
    assert_eq!(
        book.ignore_number_text(SHEET, &[pos(0, 0)], false).unwrap(),
        1
    );
    assert!(!book.number_text_flag(SHEET, pos(0, 0)));
    let reopened = saved_and_reopened(&book);
    assert!(reopened.number_text_flag(SHEET, pos(0, 0)));
}

#[test]
fn editing_an_ignored_cell_reflags_it() {
    let mut book = Workbook::new_empty().unwrap();
    book.set_input(SHEET, pos(0, 0), "'49").unwrap();
    book.ignore_number_text(SHEET, &[pos(0, 0)], true).unwrap();
    assert!(!book.number_text_flag(SHEET, pos(0, 0)));
    book.set_input(SHEET, pos(0, 0), "'50").unwrap();
    assert!(book.number_text_flag(SHEET, pos(0, 0)));
    book.undo().unwrap();
    assert_eq!(book.cell(SHEET, pos(0, 0)).number, None);
    assert!(book.number_text_ignored(SHEET, pos(0, 0)));
    book.redo().unwrap();
    assert!(book.number_text_flag(SHEET, pos(0, 0)));
}

#[test]
fn a_replace_that_stops_half_way_forgets_the_written_cells_only() {
    let mut source = rust_xlsxwriter::Workbook::new();
    let sheet = source.add_worksheet();
    sheet.write_array_formula(0, 1, 1, 1, "{=A1:A2*2}").unwrap();
    sheet.write_string(0, 3, "5").unwrap();
    sheet.write_string(3, 0, "1").unwrap();
    let bytes = source.save_to_buffer().unwrap();
    let mut book = Workbook::from_xlsx_bytes(&bytes, "array").unwrap();
    book.ignore_number_text(SHEET, &[pos(0, 3), pos(3, 0)], true)
        .unwrap();
    let inputs = [(0, 3, "'6"), (1, 1, "x"), (3, 0, "'2")]
        .map(|(row, col, text)| (pos(row, col), text.to_string()));
    assert!(book.set_scattered_inputs(SHEET, &inputs).is_err());
    assert_eq!(flags(&book, &["D1", "A4"]), [true, false]);
    book.undo().unwrap();
    assert_eq!(book.input(SHEET, pos(0, 3)).trim_start_matches('\''), "5");
    assert_eq!(flags(&book, &["D1", "A4"]), [false, false]);
    book.undo().unwrap();
    assert_eq!(flags(&book, &["D1", "A4"]), [true, true]);
}

// B2:B3 holds an array formula no command may split; D2 is ignored.
fn book_with_an_array() -> Workbook {
    let mut source = rust_xlsxwriter::Workbook::new();
    let sheet = source.add_worksheet();
    sheet.write_array_formula(1, 1, 2, 1, "{=A1:A2*2}").unwrap();
    sheet.write_string(0, 3, "5").unwrap();
    sheet.write_string(1, 3, "6").unwrap();
    let bytes = source.save_to_buffer().unwrap();
    let mut book = Workbook::from_xlsx_bytes(&bytes, "array").unwrap();
    book.ignore_number_text(SHEET, &[pos(1, 3)], true).unwrap();
    book
}

#[test]
fn a_refused_command_forgets_no_ignore() {
    let commands: [fn(&mut Workbook) -> bool; 5] = [
        |book| book.clear(SHEET, range("B2:D2")).is_err(),
        |book| book.clear_all(SHEET, range("B2:D2")).is_err(),
        |book| book.fill(SHEET, range("B1:D2"), true).is_err(),
        |book| {
            book.extend(SHEET, range("B1:D1"), range("B1:D2"), FillMode::Copy)
                .is_err()
        },
        |book| {
            book.remove_duplicate_rows(
                SHEET,
                range("D1:D2"),
                HeaderRow::Absent,
                &[ColIdx::clamped(0)],
            )
            .is_err()
        },
    ];
    for (index, refused) in commands.into_iter().enumerate() {
        let mut book = book_with_an_array();
        assert!(refused(&mut book), "{index}");
        assert_eq!(flags(&book, &["D1", "D2"]), [true, false], "{index}");
        let reopened = saved_and_reopened(&book);
        assert_eq!(flags(&reopened, &["D1", "D2"]), [true, false], "{index}");
        book.undo().unwrap();
        assert_eq!(flags(&book, &["D1", "D2"]), [true, true], "{index}");
    }
}

#[test]
fn removing_no_duplicates_forgets_no_ignore() {
    let mut book = text_rows(&[&["1"], &["2"]]);
    book.ignore_number_text(SHEET, &[pos(0, 0)], true).unwrap();
    let rows = book
        .remove_duplicate_rows(
            SHEET,
            range("A1:A2"),
            HeaderRow::Absent,
            &[ColIdx::clamped(0)],
        )
        .unwrap();
    assert_eq!(rows.removed, 0);
    assert_eq!(flags(&book, &["A1", "A2"]), [false, true]);
    let reopened = saved_and_reopened(&book);
    assert_eq!(flags(&reopened, &["A1", "A2"]), [false, true]);
}

#[test]
fn clearing_whole_columns_gives_the_ignores_back_with_the_contents() {
    let mut book = text_rows(&[&["1"]]);
    book.ignore_number_text(SHEET, &[pos(0, 0)], true).unwrap();
    let column = Range::new(pos(0, 0), pos(1_048_575, 0));
    book.clear_all(SHEET, column).unwrap();
    assert!(!book.number_text_ignored(SHEET, pos(0, 0)));
    while book.input(SHEET, pos(0, 0)).is_empty() {
        book.undo().unwrap();
    }
    assert!(book.number_text_ignored(SHEET, pos(0, 0)));
}

#[test]
fn a_command_over_filtered_rows_keeps_the_ignores_of_those_it_skips() {
    type Command = fn(&mut Workbook);
    let commands: [(&str, Command, [bool; 3]); 4] = [
        (
            "clear",
            |book| book.clear(SHEET, range("B2:B4")).unwrap(),
            [false, true, false],
        ),
        (
            "clear all",
            |book| book.clear_all(SHEET, range("B2:B4")).unwrap(),
            [false, true, false],
        ),
        (
            "fill",
            |book| book.fill(SHEET, range("B2:B4"), true).unwrap(),
            [true, true, false],
        ),
        (
            "extend",
            |book| {
                book.extend(SHEET, range("B2:B2"), range("B2:B4"), FillMode::Copy)
                    .unwrap();
            },
            [true, true, false],
        ),
    ];
    for (name, command, left) in commands {
        let mut book = text_rows(&[&["Key", "Number"], &["x", "10"], &["y", "20"], &["x", "30"]]);
        let cells = [pos(1, 1), pos(2, 1), pos(3, 1)];
        let ignored = |book: &Workbook| cells.map(|at| book.number_text_ignored(SHEET, at));
        book.ignore_number_text(SHEET, &cells, true).unwrap();
        book.toggle_auto_filter(SHEET, range("A1:B4")).unwrap();
        let shown = ShownValues {
            values: vec!["x".to_string()],
            blanks: false,
        };
        book.set_column_filter(SHEET, ColIdx::clamped(0), Some(shown))
            .unwrap();
        command(&mut book);
        assert_eq!(ignored(&book), left, "{name}");
        book.undo().unwrap();
        assert_eq!(ignored(&book), [true; 3], "{name}");
        book.redo().unwrap();
        assert_eq!(ignored(&book), left, "{name}");
    }
}

#[test]
fn hidden_rows_convert_and_report_it() {
    let hidden = Range::new(pos(1, 0), pos(1, 16383));
    let mut book = text_rows(&[&["49"], &["30"]]);
    book.set_rows_hidden(SHEET, hidden, true).unwrap();
    let outcome = book.convert_number_text(SHEET, range("A1:A2")).unwrap();
    assert_eq!(outcome.converted, 2);
    assert!(outcome.hidden);
    assert_eq!(book.cell(SHEET, pos(1, 0)).number, Some(30.0));
}

#[test]
fn ignoring_a_non_flagged_cell_counts_nothing() {
    let mut book = text_rows(&[&["apple"]]);
    assert_eq!(
        book.ignore_number_text(SHEET, &[pos(0, 0)], true).unwrap(),
        0
    );
}

#[test]
fn spanish_separators_flag_and_convert() {
    use zenkai_engine::SPANISH;
    let mut book = text_rows(&[&["1.234,50"]]);
    assert!(!book.number_text_flag(SHEET, pos(0, 0)));
    book.set_number_separators(SPANISH);
    assert!(book.number_text_flag(SHEET, pos(0, 0)));
    let outcome = book.convert_number_text(SHEET, range("A1")).unwrap();
    assert_eq!(outcome.converted, 1);
    assert_eq!(book.cell(SHEET, pos(0, 0)).number, Some(1234.5));
}

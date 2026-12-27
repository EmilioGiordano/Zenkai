use std::sync::atomic::AtomicBool;

use proptest::prelude::*;
use zenkai_types::{CellPos, CellStyle, ColIdx, Range, RowIdx, SheetId, StyleChange, ValueKind};

use crate::error::EngineError;
use crate::paste_operation::{Loss, MathPaste, MathPasted, Operand, Operation};
use crate::paste_special::{Blanks, Orientation, PasteContent};
use crate::workbook::{Engine, Workbook};

const SHEET: SheetId = SheetId(0);

fn pos(a1: &str) -> CellPos {
    CellPos::parse_a1(a1).unwrap()
}

fn range(a1: &str) -> Range {
    Range::parse_a1(a1).unwrap()
}

fn book_with(cells: &[(&str, &str)]) -> Workbook {
    let mut book = Workbook::new_empty().unwrap();
    for (cell, input) in cells {
        book.set_input(SHEET, pos(cell), input).unwrap();
    }
    book
}

// The copied cells as the app reads them: the computed value, row by row.
fn operands(book: &Workbook, source: &str) -> Vec<Vec<Operand>> {
    let source = range(source);
    (source.start.row.get()..=source.end.row.get())
        .map(|row| {
            (source.start.col.get()..=source.end.col.get())
                .map(|col| {
                    let at = CellPos::new(
                        RowIdx::clamped(i64::from(row)),
                        ColIdx::clamped(i64::from(col)),
                    );
                    let view = book.cell(SHEET, at);
                    match (view.kind, view.number) {
                        (ValueKind::Number, Some(number)) => Operand::Number(number),
                        (ValueKind::Empty, _) => Operand::Blank,
                        (ValueKind::Error, _) => Operand::Error(view.text),
                        (ValueKind::Text, _) => Operand::Text(view.text),
                        _ => Operand::Logical(view.text),
                    }
                })
                .collect()
        })
        .collect()
}

fn math<'a>(
    source: &'a [Vec<Operand>],
    operation: Operation,
    blanks: Blanks,
    orientation: Orientation,
) -> MathPaste<'a> {
    MathPaste {
        source,
        orientation,
        operation,
        blanks,
    }
}

fn no_cancel() -> AtomicBool {
    AtomicBool::new(false)
}

fn apply(
    book: &mut Workbook,
    source: &str,
    target: &str,
    operation: Operation,
    blanks: Blanks,
) -> MathPasted {
    let source = operands(book, source);
    let math = math(&source, operation, blanks, Orientation::AsCopied);
    let losses = book
        .math_losses(SHEET, range(target), &math, &no_cancel())
        .unwrap();
    book.paste_math(SHEET, range(target), &math, &losses, &no_cancel())
        .unwrap()
}

fn losses_of(
    book: &Workbook,
    source: &str,
    target: &str,
    operation: Operation,
    blanks: Blanks,
) -> Vec<Loss> {
    let source = operands(book, source);
    let math = math(&source, operation, blanks, Orientation::AsCopied);
    book.math_losses(SHEET, range(target), &math, &no_cancel())
        .unwrap()
}

fn inputs(book: &Workbook, cells: &[&str]) -> Vec<String> {
    cells
        .iter()
        .map(|cell| book.input(SHEET, pos(cell)))
        .collect()
}

fn shown(book: &Workbook, cells: &[&str]) -> Vec<String> {
    cells
        .iter()
        .map(|cell| book.cell(SHEET, pos(cell)).text)
        .collect()
}

fn number(book: &Workbook, cell: &str) -> f64 {
    book.cell(SHEET, pos(cell)).number.unwrap()
}

fn loss(result: &str, cells: &[&str]) -> Loss {
    Loss {
        result: result.to_string(),
        count: cells.len() as u64,
        first: cells.iter().take(4).map(|cell| pos(cell)).collect(),
    }
}

fn prices() -> Workbook {
    book_with(&[
        ("B2", "1.1"),
        ("D2", "49"),
        ("D3", "19"),
        ("D4", "7.5"),
        ("D5", "3.2"),
    ])
}

#[test]
fn multiplying_a_column_by_a_copied_factor_matches_excel() {
    let mut book = prices();
    let pasted = apply(&mut book, "B2", "D2:D5", Operation::Multiply, Blanks::Paste);
    assert_eq!(
        pasted,
        MathPasted::Written {
            text_left: 0,
            cells: 4,
            settled: vec![range("D2:D5")]
        }
    );
    for (cell, price) in [("D2", 49.0), ("D3", 19.0), ("D4", 7.5), ("D5", 3.2)] {
        assert_eq!(number(&book, cell), price * 1.1, "{cell}");
    }
}

#[test]
fn each_operation_applies_to_the_destination_value() {
    for (operation, expected) in [
        (Operation::Add, [59.0, 29.0]),
        (Operation::Subtract, [39.0, 9.0]),
        (Operation::Multiply, [490.0, 190.0]),
        (Operation::Divide, [4.9, 1.9]),
        (Operation::None, [10.0, 10.0]),
    ] {
        let mut book = book_with(&[("B2", "10"), ("D2", "49"), ("D3", "19")]);
        apply(&mut book, "B2", "D2:D3", operation, Blanks::Paste);
        assert_eq!(
            [number(&book, "D2"), number(&book, "D3")],
            expected,
            "{operation:?}"
        );
    }
}

#[test]
fn a_destination_formula_is_rewritten_and_keeps_following_its_inputs() {
    for (operation, input, value) in [
        (Operation::Add, "=(C2*49)+10", 598.0),
        (Operation::Subtract, "=(C2*49)-10", 578.0),
        (Operation::Multiply, "=(C2*49)*10", 5880.0),
        (Operation::Divide, "=(C2*49)/10", 58.8),
    ] {
        let mut book = book_with(&[("B2", "10"), ("C2", "12"), ("D2", "=C2*49")]);
        apply(&mut book, "B2", "D2", operation, Blanks::Paste);
        assert_eq!(book.input(SHEET, pos("D2")), input);
        assert_eq!(number(&book, "D2"), value);
        book.set_input(SHEET, pos("C2"), "1").unwrap();
        assert_ne!(number(&book, "D2"), value, "the formula was frozen");
        book.undo().unwrap();
        book.undo().unwrap();
        assert_eq!(book.input(SHEET, pos("D2")), "=C2*49");
    }
}

#[test]
fn a_destination_formula_is_wrapped_before_the_operation_applies() {
    for (operation, input, value) in [
        (Operation::Multiply, "=(C2+49)*10", 610.0),
        (Operation::Divide, "=(C2+49)/10", 6.1),
    ] {
        let mut book = book_with(&[("B2", "10"), ("C2", "12"), ("D2", "=C2+49")]);
        apply(&mut book, "B2", "D2", operation, Blanks::Paste);
        assert_eq!(book.input(SHEET, pos("D2")), input);
        assert_eq!(number(&book, "D2"), value);
    }
}

#[test]
fn a_negative_operand_is_wrapped_in_a_formula() {
    let mut book = book_with(&[("B2", "-4"), ("D2", "=C2*49")]);
    apply(&mut book, "B2", "D2", Operation::Add, Blanks::Paste);
    assert_eq!(book.input(SHEET, pos("D2")), "=(C2*49)+(-4)");
    assert_eq!(number(&book, "D2"), -4.0);
}

#[test]
fn text_destinations_stay_and_are_counted_blanks_count_as_zero_and_errors_stay() {
    let mut book = book_with(&[
        ("B2", "10"),
        ("D2", "Total"),
        ("D3", "29"),
        ("D4", "n/a"),
        ("D6", "=1/0"),
    ]);
    let pasted = apply(&mut book, "B2", "D2:D6", Operation::Add, Blanks::Paste);
    assert_eq!(
        pasted,
        MathPasted::Written {
            text_left: 2,
            cells: 3,
            settled: vec![range("D3"), range("D5:D6")]
        }
    );
    assert_eq!(
        shown(&book, &["D2", "D3", "D4", "D5", "D6"]),
        ["Total", "39", "n/a", "10", "#DIV/0!"]
    );
    let mut book = book_with(&[("B2", "1.1")]);
    apply(&mut book, "B2", "D2", Operation::Multiply, Blanks::Paste);
    assert_eq!(shown(&book, &["D2"]), ["0"]);
}

#[test]
fn an_error_constant_stays_and_a_formula_that_errors_is_rewritten_like_any_formula() {
    let mut book = book_with(&[("B2", "10"), ("D2", "=NA()"), ("D3", "#N/A"), ("D4", "49")]);
    let pasted = apply(&mut book, "B2", "D2:D4", Operation::Add, Blanks::Paste);
    assert_eq!(
        pasted,
        MathPasted::Written {
            text_left: 0,
            cells: 2,
            settled: vec![range("D2"), range("D4")]
        }
    );
    assert_eq!(
        inputs(&book, &["D2", "D3", "D4"]),
        ["=(NA())+10", "#N/A", "59"]
    );
    assert_eq!(shown(&book, &["D2", "D3", "D4"]), ["#N/A", "#N/A", "59"]);
}

#[test]
fn a_blank_destination_that_becomes_an_error_is_a_loss() {
    let book = book_with(&[("B2", "n/a"), ("D3", "49")]);
    assert_eq!(
        losses_of(&book, "B2", "D2:D3", Operation::Add, Blanks::Paste),
        [loss("#VALUE!", &["D2", "D3"])]
    );
    let book = book_with(&[("B2", "=NA()"), ("D3", "49")]);
    assert_eq!(
        losses_of(&book, "B2", "D2:D3", Operation::Multiply, Blanks::Paste),
        [loss("#N/A", &["D2", "D3"])]
    );
    let book = book_with(&[("B2", "2"), ("D2", "5")]);
    assert_eq!(
        losses_of(&book, "B2:B4", "D2:D4", Operation::Divide, Blanks::Paste),
        [loss("#DIV/0!", &["D3", "D4"])]
    );
}

#[test]
fn a_text_source_turns_numeric_and_formula_destinations_into_value_errors() {
    let mut book = book_with(&[
        ("B2", "n/a"),
        ("D2", "49"),
        ("D3", "=C2*2"),
        ("D4", "Total"),
    ]);
    let found = losses_of(&book, "B2", "D2:D4", Operation::Add, Blanks::Paste);
    assert_eq!(found, [loss("#VALUE!", &["D2", "D3"])]);
    apply(&mut book, "B2", "D2:D4", Operation::Add, Blanks::Paste);
    assert_eq!(
        shown(&book, &["D2", "D3", "D4"]),
        ["#VALUE!", "#VALUE!", "Total"]
    );
}

#[test]
fn an_error_source_reaches_every_numeric_destination() {
    let mut book = book_with(&[("B2", "=NA()"), ("D2", "49"), ("D3", "19")]);
    let found = losses_of(&book, "B2", "D2:D3", Operation::Multiply, Blanks::Paste);
    assert_eq!(found, [loss("#N/A", &["D2", "D3"])]);
    apply(&mut book, "B2", "D2:D3", Operation::Multiply, Blanks::Paste);
    assert_eq!(shown(&book, &["D2", "D3"]), ["#N/A", "#N/A"]);
}

#[test]
fn dividing_by_zero_or_by_a_blank_is_a_loss_and_skipping_blanks_avoids_it() {
    let book = book_with(&[("B2", "0"), ("D2", "49"), ("D3", "19")]);
    assert_eq!(
        losses_of(&book, "B2", "D2:D3", Operation::Divide, Blanks::Paste),
        [loss("#DIV/0!", &["D2", "D3"])]
    );
    let mut book = book_with(&[("B2", "2"), ("D2", "49"), ("D3", "19"), ("D4", "7")]);
    assert_eq!(
        losses_of(&book, "B2:B4", "D2:D4", Operation::Divide, Blanks::Paste),
        [loss("#DIV/0!", &["D3", "D4"])]
    );
    assert!(losses_of(&book, "B2:B4", "D2:D4", Operation::Divide, Blanks::Skip).is_empty());
    apply(&mut book, "B2:B4", "D2:D4", Operation::Divide, Blanks::Skip);
    assert_eq!(shown(&book, &["D2", "D3", "D4"]), ["24.5", "19", "7"]);
}

#[test]
fn multiplying_by_a_blank_is_a_loss_only_for_what_held_a_value() {
    let book = book_with(&[
        ("B2", "1.1"),
        ("D2", "49"),
        ("D3", "19"),
        ("D4", "0"),
        ("D5", "=C2"),
        ("D6", "text"),
    ]);
    let found = losses_of(&book, "B2:B6", "D2:D6", Operation::Multiply, Blanks::Paste);
    assert_eq!(found, [loss("0", &["D3", "D5"])]);
}

#[test]
fn adding_or_subtracting_a_blank_changes_nothing_and_loses_nothing() {
    for operation in [Operation::Add, Operation::Subtract] {
        let mut book = book_with(&[("B2", "5"), ("D2", "49"), ("D3", "19"), ("D4", "=C2")]);
        let before = inputs(&book, &["D3", "D4"]);
        assert!(losses_of(&book, "B2:B4", "D2:D4", operation, Blanks::Paste).is_empty());
        apply(&mut book, "B2:B4", "D2:D4", operation, Blanks::Paste);
        assert_eq!(inputs(&book, &["D3", "D4"]), before);
    }
}

#[test]
fn skip_blanks_leaves_the_target_where_the_source_is_blank_and_off_clears_it() {
    let cells = [
        ("B2", "1.1"),
        ("B4", "2"),
        ("D2", "49"),
        ("D3", "19"),
        ("D4", "7.5"),
        ("D5", "3.2"),
    ];
    let mut book = book_with(&cells);
    apply(&mut book, "B2:B5", "D2:D5", Operation::None, Blanks::Skip);
    assert_eq!(
        shown(&book, &["D2", "D3", "D4", "D5"]),
        ["1.1", "19", "2", "3.2"]
    );
    let mut book = book_with(&cells);
    apply(&mut book, "B2:B5", "D2:D5", Operation::None, Blanks::Paste);
    assert_eq!(
        shown(&book, &["D2", "D3", "D4", "D5"]),
        ["1.1", "", "2", ""]
    );
    let mut book = book_with(&cells);
    apply(
        &mut book,
        "B2:B5",
        "D2:D5",
        Operation::Multiply,
        Blanks::Skip,
    );
    assert_eq!(number(&book, "D2"), 49.0 * 1.1);
    assert_eq!(shown(&book, &["D3", "D5"]), ["19", "3.2"]);
}

#[test]
fn a_multi_cell_source_repeats_over_a_selection_that_holds_it_whole_times() {
    let mut book = book_with(&[
        ("B2", "10"),
        ("B3", "20"),
        ("D2", "49"),
        ("D3", "19"),
        ("D4", "7.5"),
        ("D5", "3.2"),
    ]);
    apply(&mut book, "B2:B3", "D2:D5", Operation::Add, Blanks::Paste);
    assert_eq!(
        shown(&book, &["D2", "D3", "D4", "D5"]),
        ["59", "39", "17.5", "23.2"]
    );
}

#[test]
fn a_transposed_source_is_turned_over_before_it_operates() {
    let mut book = book_with(&[("B2", "10"), ("B3", "-4"), ("D2", "49"), ("E2", "19")]);
    let source = operands(&book, "B2:B3");
    let math = math(
        &source,
        Operation::Add,
        Blanks::Paste,
        Orientation::Transposed,
    );
    book.paste_math(SHEET, range("D2:E2"), &math, &[], &no_cancel())
        .unwrap();
    assert_eq!(shown(&book, &["D2", "E2"]), ["59", "15"]);
}

#[test]
fn the_write_refuses_losses_that_are_not_the_approved_ones_and_writes_nothing() {
    let mut book = book_with(&[("B2", "0"), ("D2", "49"), ("D3", "19")]);
    let source = operands(&book, "B2");
    let math = math(
        &source,
        Operation::Divide,
        Blanks::Paste,
        Orientation::AsCopied,
    );
    let outcome = book
        .paste_math(SHEET, range("D2:D3"), &math, &[], &no_cancel())
        .unwrap();
    assert_eq!(
        outcome,
        MathPasted::Changed(vec![loss("#DIV/0!", &["D2", "D3"])])
    );
    assert_eq!(shown(&book, &["D2", "D3"]), ["49", "19"]);
    let approved = [loss("#DIV/0!", &["D2", "D3"])];
    book.paste_math(SHEET, range("D2:D3"), &math, &approved, &no_cancel())
        .unwrap();
    assert_eq!(shown(&book, &["D2", "D3"]), ["#DIV/0!", "#DIV/0!"]);
    book.undo().unwrap();
    assert_eq!(shown(&book, &["D2", "D3"]), ["49", "19"]);
}

#[test]
fn a_loss_names_four_cells_and_counts_all_of_them() {
    let targets: Vec<String> = (2..=8).map(|row| format!("D{row}")).collect();
    let mut book = Workbook::new_empty().unwrap();
    book.set_input(SHEET, pos("B2"), "0").unwrap();
    for cell in &targets {
        book.set_input(SHEET, pos(cell), "5").unwrap();
    }
    let found = losses_of(&book, "B2", "D2:D8", Operation::Divide, Blanks::Paste);
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].count, 7);
    assert_eq!(found[0].first, [pos("D2"), pos("D3"), pos("D4"), pos("D5")]);
}

#[test]
fn a_cancel_stops_before_anything_is_written() {
    let mut book = prices();
    let source = operands(&book, "B2");
    let math = math(
        &source,
        Operation::Multiply,
        Blanks::Paste,
        Orientation::AsCopied,
    );
    let cancel = AtomicBool::new(true);
    let outcome = book.paste_math(SHEET, range("D2:D5"), &math, &[], &cancel);
    assert!(
        matches!(outcome, Err(EngineError::Cancelled)),
        "{outcome:?}"
    );
    assert_eq!(
        shown(&book, &["D2", "D3", "D4", "D5"]),
        ["49", "19", "7.5", "3.2"]
    );
}

#[test]
fn a_paste_over_too_many_cells_is_refused() {
    let book = prices();
    let source = operands(&book, "B2");
    let math = math(
        &source,
        Operation::Multiply,
        Blanks::Paste,
        Orientation::AsCopied,
    );
    let outcome = book.math_losses(SHEET, range("A1:Z100000"), &math, &no_cancel());
    assert!(matches!(outcome, Err(EngineError::FillTooManyCells)));
}

fn snapshot(book: &Workbook) -> Vec<(String, String, CellStyle)> {
    (1..=8u32)
        .flat_map(|row| (1..=8u16).map(move |col| (row, col)))
        .map(|(row, col)| {
            let at = CellPos::new(
                RowIdx::clamped(i64::from(row - 1)),
                ColIdx::clamped(i64::from(col - 1)),
            );
            let cell = book.cell(SHEET, at);
            (book.input(SHEET, at), cell.text, cell.style)
        })
        .collect()
}

#[test]
fn an_operation_is_one_undo_step_and_redo_brings_it_back() {
    let mut book = book_with(&[("B2", "10"), ("D2", "49"), ("D3", "=C2*2"), ("D4", "txt")]);
    let before = snapshot(&book);
    apply(&mut book, "B2", "D2:D4", Operation::Add, Blanks::Paste);
    let after = snapshot(&book);
    assert_ne!(before, after);
    book.undo().unwrap();
    assert_eq!(snapshot(&book), before);
    book.redo().unwrap();
    assert_eq!(snapshot(&book), after);
}

#[test]
fn values_with_skip_blanks_keep_the_formats_of_the_target() {
    let mut book = book_with(&[("B2", "1"), ("D2", "49"), ("D3", "19")]);
    book.apply_style(SHEET, range("D3"), StyleChange::Bold(true))
        .unwrap();
    apply(&mut book, "B2:B3", "D2:D3", Operation::None, Blanks::Skip);
    assert!(book.cell(SHEET, pos("D3")).style.bold);
    assert_eq!(shown(&book, &["D2", "D3"]), ["1", "19"]);
}

fn operand_text() -> impl Strategy<Value = &'static str> {
    prop::sample::select(vec!["", "0", "1.1", "-4", "10", "text", "=NA()", "=C5+1"])
}

fn target_text() -> impl Strategy<Value = &'static str> {
    prop::sample::select(vec![
        "", "0", "49", "7.5", "-3", "text", "=A1*2", "=1/0", "=NA()",
    ])
}

proptest! {
    #[test]
    fn an_operation_followed_by_undo_leaves_the_sheet_as_it_was(
        source in prop::collection::vec(operand_text(), 6),
        target in prop::collection::vec(target_text(), 12),
        operation in 0usize..5,
        skip in any::<bool>(),
        transposed in any::<bool>(),
    ) {
        let mut book = Workbook::new_empty().unwrap();
        for (index, input) in source.iter().enumerate() {
            let at = CellPos::new(
                RowIdx::clamped(i64::try_from(index / 2).unwrap()),
                ColIdx::clamped(i64::try_from(index % 2).unwrap()),
            );
            book.set_input(SHEET, at, input).unwrap();
        }
        for (index, input) in target.iter().enumerate() {
            let at = CellPos::new(
                RowIdx::clamped(i64::try_from(index / 4).unwrap()),
                ColIdx::clamped(i64::try_from(index % 4).unwrap() + 4),
            );
            book.set_input(SHEET, at, input).unwrap();
        }
        let operation = [
            Operation::None,
            Operation::Add,
            Operation::Subtract,
            Operation::Multiply,
            Operation::Divide,
        ][operation];
        let blanks = if skip { Blanks::Skip } else { Blanks::Paste };
        let orientation = if transposed { Orientation::Transposed } else { Orientation::AsCopied };
        let operands = operands(&book, "A1:B3");
        let math = math(&operands, operation, blanks, orientation);
        let target = if transposed { range("E1:G2") } else { range("E1:F3") };
        let before = snapshot(&book);
        let found = book.math_losses(SHEET, target, &math, &no_cancel()).unwrap();
        let pasted = book.paste_math(SHEET, target, &math, &found, &no_cancel()).unwrap();
        prop_assert!(matches!(pasted, MathPasted::Written { .. }), "{pasted:?}");
        if snapshot(&book) != before {
            book.undo().unwrap();
            prop_assert_eq!(snapshot(&book), before);
        }
    }
}

#[test]
fn skip_blanks_keeps_content_and_format_where_the_copy_is_empty_for_every_content_kind() {
    for content in [
        PasteContent::All,
        PasteContent::Formulas,
        PasteContent::Formats,
    ] {
        let mut book = book_with(&[("B2", "5"), ("B4", "6"), ("D2", "49"), ("D3", "19")]);
        book.apply_style(SHEET, range("B2"), StyleChange::Italic(true))
            .unwrap();
        book.apply_style(SHEET, range("D3"), StyleChange::Bold(true))
            .unwrap();
        let copied = book.copy(SHEET, range("B2:B4")).unwrap();
        book.paste_special(
            SHEET,
            range("D2"),
            &copied,
            content,
            Orientation::AsCopied,
            Blanks::Skip,
        )
        .unwrap();
        let kept = book.cell(SHEET, pos("D3"));
        assert!(kept.style.bold, "{content:?}");
        if content != PasteContent::Formats {
            assert_eq!(kept.text, "19", "{content:?}");
            assert_eq!(book.cell(SHEET, pos("D2")).text, "5", "{content:?}");
        }
        let mut book2 = book_with(&[("B2", "5"), ("B4", "6"), ("D3", "19")]);
        book2
            .apply_style(SHEET, range("D3"), StyleChange::Bold(true))
            .unwrap();
        let copied = book2.copy(SHEET, range("B2:B4")).unwrap();
        book2
            .paste_special(
                SHEET,
                range("D2"),
                &copied,
                content,
                Orientation::AsCopied,
                Blanks::Paste,
            )
            .unwrap();
        if content != PasteContent::Formats {
            assert_eq!(book2.cell(SHEET, pos("D3")).text, "", "{content:?}");
        }
    }
}

#[test]
fn a_single_cell_is_pasted_over_every_cell_of_a_selection() {
    let mut book = book_with(&[("B2", "=A1+1")]);
    book.apply_style(SHEET, range("B2"), StyleChange::Bold(true))
        .unwrap();
    let copied = book.copy(SHEET, range("B2")).unwrap();
    for content in [
        PasteContent::All,
        PasteContent::Formulas,
        PasteContent::Formats,
    ] {
        book.paste_special(
            SHEET,
            range("D2:D4"),
            &copied,
            content,
            Orientation::AsCopied,
            Blanks::Paste,
        )
        .unwrap();
    }
    assert_eq!(
        inputs(&book, &["D2", "D3", "D4"]),
        ["=C1+1", "=C2+1", "=C3+1"]
    );
    assert!(book.cell(SHEET, pos("D4")).style.bold);
    book.undo().unwrap();
    book.undo().unwrap();
    book.undo().unwrap();
    assert_eq!(inputs(&book, &["D2", "D3", "D4"]), ["", "", ""]);
}

// Text numbers in D1:D3, ignored, and the copied values 7 and 9 around a blank in E1:E3.
fn book_with_ignored_targets() -> Workbook {
    let mut book = book_with(&[
        ("D1", "'10"),
        ("D2", "'20"),
        ("D3", "'30"),
        ("E1", "7"),
        ("E3", "9"),
    ]);
    book.ignore_number_text(SHEET, &[pos("D1"), pos("D2"), pos("D3")], true)
        .unwrap();
    assert_ignored(&book, "D1:D3");
    book
}

// In memory and in what a save writes.
fn assert_ignored(book: &Workbook, sqref: &str) {
    let id = book.sheet_key(SHEET).unwrap();
    assert_eq!(book.ignored.sqref_for(id), sqref);
    let written = book
        .carried
        .get(id)
        .map(|settings| settings.elements.ignored_error_parts().0)
        .unwrap_or_default();
    assert_eq!(written.join(" "), sqref);
}

fn paste_blocks(book: &mut Workbook, source: &str, target: &str, blanks: Blanks) {
    let copied = book.copy(SHEET, range(source)).unwrap();
    book.paste_special(
        SHEET,
        range(target),
        &copied,
        PasteContent::All,
        Orientation::AsCopied,
        blanks,
    )
    .unwrap();
}

#[test]
fn a_grouped_paste_over_ignored_cells_undoes_and_redoes_their_ignores() {
    let mut book = book_with_ignored_targets();
    book.as_one_undo_step(|book| {
        paste_blocks(book, "E1", "D1", Blanks::Paste);
        paste_blocks(book, "E3", "D3", Blanks::Paste);
        Ok(())
    })
    .unwrap();
    assert_ignored(&book, "D2");
    book.undo().unwrap();
    assert_eq!(shown(&book, &["D1", "D3"]), ["10", "30"]);
    assert_ignored(&book, "D1:D3");
    book.redo().unwrap();
    assert_eq!(shown(&book, &["D1", "D3"]), ["7", "9"]);
    assert_ignored(&book, "D2");
    book.undo().unwrap();
    book.undo().unwrap();
    assert_ignored(&book, "");
    book.redo().unwrap();
    assert_ignored(&book, "D1:D3");
}

#[test]
fn a_cancelled_group_gives_back_the_ignores_and_their_history() {
    let mut book = book_with_ignored_targets();
    let cancelled = book.as_one_undo_step(|book| {
        paste_blocks(book, "E1", "D1", Blanks::Paste);
        Err::<(), EngineError>(EngineError::Cancelled)
    });
    assert!(matches!(cancelled, Err(EngineError::Cancelled)));
    assert_ignored(&book, "D2:D3");
    book.undo().unwrap();
    assert_eq!(shown(&book, &["D1"]), ["10"]);
    assert_ignored(&book, "D1:D3");
    book.undo().unwrap();
    assert_ignored(&book, "");
}

#[test]
fn a_group_that_fails_before_writing_forgets_no_ignore() {
    let mut book = book_with_ignored_targets();
    let failed = book.as_one_undo_step(|book| {
        book.log_content(SHEET, range("D1:D3"));
        Err::<(), EngineError>(EngineError::Cancelled)
    });
    assert!(failed.is_err());
    assert_ignored(&book, "D1:D3");
}

#[test]
fn values_and_operations_refused_after_their_first_cells_write_nothing() {
    let mut book = book_with(&[
        ("B1", "1"),
        ("B2", "2"),
        ("B3", "3"),
        ("E1", "7"),
        ("E2", "8"),
    ]);
    // An array over E3:E4, which the paste does not cover whole.
    book.model
        .set_user_array_formula(0, 3, 5, 1, 2, "=B1:B2*2")
        .unwrap();
    let cells = ["E1", "E2", "E3", "E4"];
    let (before, depth) = (inputs(&book, &cells), book.undo_depth());
    for (source, operation) in [
        ("B1", Operation::None),
        ("B1:B3", Operation::None),
        ("B1", Operation::Add),
    ] {
        for blanks in [Blanks::Paste, Blanks::Skip] {
            let source = operands(&book, source);
            let math = math(&source, operation, blanks, Orientation::AsCopied);
            let losses = book.math_losses(SHEET, range("E1:E3"), &math, &no_cancel());
            let pasted = losses.and_then(|losses| {
                book.paste_math(SHEET, range("E1:E3"), &math, &losses, &no_cancel())
            });
            assert!(pasted.is_err(), "{operation:?} {blanks:?}");
            assert_eq!(inputs(&book, &cells), before, "{operation:?} {blanks:?}");
            assert_eq!(book.undo_depth(), depth);
        }
    }
}

#[test]
fn a_tiled_paste_that_stops_writes_nothing_and_keeps_the_ignores() {
    let mut book = book_with(&[
        ("A1", "Key"),
        ("A2", "x"),
        ("A3", "y"),
        ("A4", "x"),
        ("B1", "Number"),
        ("B2", "'10"),
        ("B3", "'20"),
        ("B4", "'30"),
        ("E1", "7"),
    ]);
    let cells = [pos("B2"), pos("B3"), pos("B4")];
    book.ignore_number_text(SHEET, &cells, true).unwrap();
    book.toggle_auto_filter(SHEET, range("A1:B4")).unwrap();
    let only_x = zenkai_types::ShownValues {
        values: vec!["x".to_string()],
        blanks: false,
    };
    book.set_column_filter(SHEET, ColIdx::clamped(0), Some(only_x))
        .unwrap();
    let copied = book.copy(SHEET, range("E1")).unwrap();
    for blanks in [Blanks::Paste, Blanks::Skip] {
        let pasted = book.paste_special(
            SHEET,
            range("B2:B4"),
            &copied,
            PasteContent::All,
            Orientation::AsCopied,
            blanks,
        );
        assert!(matches!(pasted, Err(EngineError::FilteredPaste)));
        assert_eq!(shown(&book, &["B2", "B3", "B4"]), ["10", "20", "30"]);
        assert_ignored(&book, "B2:B4");
    }
}

#[test]
fn skipping_blanks_keeps_the_ignores_of_the_cells_left_alone() {
    let mut book = book_with_ignored_targets();
    paste_blocks(&mut book, "E1:E3", "D1", Blanks::Skip);
    assert_eq!(shown(&book, &["D1", "D2", "D3"]), ["7", "20", "9"]);
    assert_ignored(&book, "D2");
    book.undo().unwrap();
    assert_ignored(&book, "D1:D3");
    apply(&mut book, "E1:E3", "D1:D3", Operation::None, Blanks::Skip);
    assert_eq!(shown(&book, &["D1", "D2", "D3"]), ["7", "20", "9"]);
    assert_ignored(&book, "D2");
    book.undo().unwrap();
    assert_ignored(&book, "D1:D3");
}

// C1 = 10, C2 empty, and an array formula that fills A1:A3.
fn books_with_an_array() -> [Workbook; 2] {
    let cells = [("B1", "1"), ("B2", "2"), ("B3", "3"), ("C1", "10")];
    let mut spilled = book_with(&cells);
    spilled.set_input(SHEET, pos("A1"), "=SEQUENCE(3)").unwrap();
    let mut entered = book_with(&cells);
    entered
        .model
        .set_user_array_formula(0, 1, 1, 1, 3, "=B1:B3*2")
        .unwrap();
    [spilled, entered]
}

// Excel: "You can't change part of an array", also over the whole of it.
#[test]
fn an_operation_over_cells_an_array_fills_is_refused_and_changes_nothing() {
    let operations = [
        Operation::Add,
        Operation::Subtract,
        Operation::Multiply,
        Operation::Divide,
    ];
    let cells = ["A1", "A2", "A3", "A4"];
    for mut book in books_with_an_array() {
        let (before, held) = (shown(&book, &cells), inputs(&book, &cells));
        let depth = book.undo_depth();
        for source in ["C1", "C2"] {
            let source = operands(&book, source);
            for target in ["A1", "A2", "A1:A3", "A2:A3", "A3:A4", "A1:B4"] {
                for operation in operations {
                    for blanks in [Blanks::Paste, Blanks::Skip] {
                        let math = math(&source, operation, blanks, Orientation::AsCopied);
                        let case = format!("{target} {operation:?} {blanks:?}");
                        let losses = book.math_losses(SHEET, range(target), &math, &no_cancel());
                        assert!(
                            matches!(losses, Err(EngineError::ArrayCellsKept)),
                            "{case}: {losses:?}"
                        );
                        let pasted =
                            book.paste_math(SHEET, range(target), &math, &[], &no_cancel());
                        assert!(
                            matches!(pasted, Err(EngineError::ArrayCellsKept)),
                            "{case}: {pasted:?}"
                        );
                        assert_eq!(shown(&book, &cells), before, "{case}");
                        assert_eq!(inputs(&book, &cells), held, "{case}");
                        assert_eq!(book.undo_depth(), depth, "{case}");
                    }
                }
            }
        }
    }
}

#[test]
fn an_operation_beside_an_array_is_applied() {
    for mut book in books_with_an_array() {
        let before = shown(&book, &["A1", "A2", "A3"]);
        apply(&mut book, "C1", "A4:A5", Operation::Add, Blanks::Paste);
        assert_eq!(shown(&book, &["A4", "A5"]), ["10", "10"]);
        assert_eq!(shown(&book, &["A1", "A2", "A3"]), before);
    }
}

#[test]
fn an_operation_over_an_array_formula_of_one_cell_still_rewrites_it() {
    let mut book = book_with(&[("B1", "1"), ("B2", "2"), ("C1", "10")]);
    book.model
        .set_user_array_formula(0, 1, 1, 1, 1, "=SUM(B1:B2*2)")
        .unwrap();
    apply(&mut book, "C1", "A1", Operation::Add, Blanks::Paste);
    assert_eq!(shown(&book, &["A1"]), ["16"]);
}

#[test]
fn values_without_an_operation_are_still_written_over_a_spilled_cell() {
    let [mut book, _] = books_with_an_array();
    apply(&mut book, "C1", "A2", Operation::None, Blanks::Paste);
    assert_eq!(shown(&book, &["A1", "A2", "A3"]), ["#SPILL!", "10", ""]);
}

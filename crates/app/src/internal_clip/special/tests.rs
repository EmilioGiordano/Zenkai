use proptest::prelude::*;
use zenkai_engine::{Blanks, Engine, EngineError, Operation, Orientation, Workbook};
use zenkai_types::{
    BorderPreset, CellPos, CellStyle, ColIdx, LineAxis, NumberFormat, Range, Rgb, RowIdx, SheetId,
    StyleChange, ValueKind,
};

use super::{Choice, Content, Merges, Paste, Refusal, Written};
use crate::internal_clip::{CopyOutcome, InternalClip};
use crate::line_size::Lines;
use crate::visible_cells::{CopyScope, CopyShape, layout_hiding};
use crate::whole_history;

const SHEET: SheetId = SheetId(0);

fn cell(text: &str) -> CellPos {
    CellPos::parse_a1(text).unwrap()
}

fn range(text: &str) -> Range {
    Range::parse_a1(text).unwrap()
}

fn choice(content: Content, orientation: Orientation) -> Choice {
    Choice {
        content,
        orientation,
        operation: Operation::None,
        blanks: Blanks::Paste,
    }
}

// B2:C3: quantities in bold blue, totals as currency:  B2 12  C2 =B2*49  B3 30  C3 =B3*19
fn order_book() -> Workbook {
    let mut book = Workbook::new_empty().unwrap();
    for (at, input) in [
        ("B2", "12"),
        ("C2", "=B2*49"),
        ("B3", "30"),
        ("C3", "=B3*19"),
    ] {
        book.set_input(SHEET, cell(at), input).unwrap();
    }
    book.apply_style(SHEET, range("B2:B3"), StyleChange::Bold(true))
        .unwrap();
    book.apply_style(
        SHEET,
        range("B2:B3"),
        StyleChange::Fill(Some(Rgb(0x1F_4E_79))),
    )
    .unwrap();
    book.apply_style(
        SHEET,
        range("C2:C3"),
        StyleChange::NumberFormat(NumberFormat::Currency),
    )
    .unwrap();
    book
}

fn copy(book: &mut Workbook, selection: &str, hidden_rows: &[u32], cut: bool) -> InternalClip {
    let selection = range(selection);
    let layout = layout_hiding(hidden_rows, &[]);
    let shape = CopyShape::of(selection, CopyScope::VisibleOnly, &layout);
    match InternalClip::copy(book, SHEET, selection, shape, cut).unwrap() {
        CopyOutcome::Copied(clip) => clip,
        _ => panic!("the copy was refused"),
    }
}

fn inputs(book: &Workbook, cells: &[&str]) -> Vec<String> {
    cells.iter().map(|at| book.input(SHEET, cell(at))).collect()
}

fn refusal(
    clip: &InternalClip,
    sheet: SheetId,
    at: CellPos,
    orientation: Orientation,
    merges: Merges<'_>,
) -> Option<Refusal> {
    clip.special_target(
        sheet,
        Range::single(at),
        CellPos::default(),
        orientation,
        merges,
    )
    .err()
}

fn no_merges() -> Merges<'static> {
    Merges {
        source: &[],
        target: &[],
    }
}

#[test]
fn values_paste_the_computed_numbers_and_keep_the_target_formats() {
    let mut book = order_book();
    book.apply_style(
        SHEET,
        range("F2"),
        StyleChange::NumberFormat(NumberFormat::Percent),
    )
    .unwrap();
    let clip = copy(&mut book, "B2:C3", &[], false);
    clip.paste_special(
        &mut book,
        SHEET,
        range("E2"),
        choice(Content::Values, Orientation::AsCopied),
    )
    .unwrap();
    assert_eq!(
        inputs(&book, &["E2", "F2", "E3", "F3"]),
        ["12", "588", "30", "570"]
    );
    assert!(!book.cell(SHEET, cell("E2")).style.bold);
    assert_eq!(book.cell(SHEET, cell("F2")).style.num_fmt, "0.00%");
    assert_eq!(
        book.cell(SHEET, cell("F3")).style.num_fmt,
        book.cell(SHEET, cell("A1")).style.num_fmt
    );
}

#[test]
fn transposed_values_swap_rows_and_columns() {
    let mut book = order_book();
    let clip = copy(&mut book, "B2:C3", &[], false);
    clip.paste_special(
        &mut book,
        SHEET,
        range("E2"),
        choice(Content::Values, Orientation::Transposed),
    )
    .unwrap();
    assert_eq!(
        inputs(&book, &["E2", "F2", "E3", "F3"]),
        ["12", "30", "588", "570"]
    );
    book.undo().unwrap();
    assert_eq!(inputs(&book, &["E2", "F2", "E3", "F3"]), ["", "", "", ""]);
}

#[test]
fn all_without_transpose_is_the_plain_paste_and_a_cut_moves_its_cells() {
    let mut book = order_book();
    let clip = copy(&mut book, "B2:C3", &[], true);
    clip.paste_special(
        &mut book,
        SHEET,
        range("E2"),
        choice(Content::All, Orientation::AsCopied),
    )
    .unwrap();
    assert_eq!(
        inputs(&book, &["E2", "F2", "E3", "F3", "B2", "C3"]),
        ["12", "=E2*49", "30", "=E3*19", "", ""]
    );
}

#[test]
fn a_copy_with_hidden_rows_pastes_transposed_as_one_row_per_column_in_one_undo_step() {
    let mut book = Workbook::new_empty().unwrap();
    let rows: Vec<Vec<String>> = (1..=10)
        .map(|row| vec![row.to_string(), format!("=A{row}*2")])
        .collect();
    book.set_inputs(SHEET, CellPos::default(), &rows).unwrap();
    let clip = copy(&mut book, "A1:B10", &[2, 3, 4], false);
    assert_eq!(clip.pasted_size(Orientation::Transposed), (2, 7));
    clip.paste_special(
        &mut book,
        SHEET,
        range("D1"),
        choice(Content::Formulas, Orientation::Transposed),
    )
    .unwrap();
    assert_eq!(
        inputs(&book, &["D1", "E1", "F1", "G1", "H1", "I1", "J1", "K1"]),
        ["1", "2", "6", "7", "8", "9", "10", ""]
    );
    assert_eq!(
        inputs(&book, &["D2", "E2", "F2", "J2", "K2"]),
        ["=D1*2", "=E1*2", "=F1*2", "=J1*2", ""]
    );
    book.undo().unwrap();
    assert_eq!(inputs(&book, &["D1", "J2"]), ["", ""]);
}

#[test]
fn formats_paste_leaves_the_target_cells_alone() {
    let mut book = order_book();
    book.set_input(SHEET, cell("E2"), "keep").unwrap();
    let clip = copy(&mut book, "B2:C3", &[], false);
    clip.paste_special(
        &mut book,
        SHEET,
        range("E2"),
        choice(Content::Formats, Orientation::AsCopied),
    )
    .unwrap();
    assert_eq!(book.input(SHEET, cell("E2")), "keep");
    assert!(book.cell(SHEET, cell("E2")).style.bold);
    assert_eq!(book.cell(SHEET, cell("F3")).style.num_fmt, "$#,##0.00");
}

fn two_by_two() -> InternalClip {
    let mut book = Workbook::new_empty().unwrap();
    copy(&mut book, "A1:B2", &[], false)
}

#[test]
fn a_paste_past_the_last_row_or_column_is_refused_for_every_option() {
    let clip = two_by_two();
    for (at, orientation, refused) in [
        ("XFD1", Orientation::AsCopied, true),
        ("XFC1", Orientation::AsCopied, false),
        ("A1048576", Orientation::AsCopied, true),
        ("A1048575", Orientation::AsCopied, false),
        ("A1048576", Orientation::Transposed, true),
        ("D1048575", Orientation::Transposed, false),
    ] {
        let outcome = refusal(&clip, SHEET, cell(at), orientation, no_merges());
        assert_eq!(
            outcome,
            refused.then_some(Refusal::PastSheetEdge),
            "{at} {orientation:?}"
        );
    }
}

// Columns A and L copied together: their hull covers B:K, which the copy never read.
#[test]
fn a_transposed_paste_into_the_gap_between_copied_columns_is_allowed() {
    let mut book = Workbook::new_empty().unwrap();
    for at in ["A1", "A2", "A3", "L1", "L2", "L3"] {
        book.set_input(SHEET, cell(at), at).unwrap();
    }
    let areas = [range("A1:A1048576"), range("L1:L1048576")];
    let runs = Lines::union_of(LineAxis::Column, &areas);
    let layout = layout_hiding(&[], &[]);
    let shape = CopyShape::of_lines(LineAxis::Column, &runs, CopyScope::Plain, &layout);
    let hull = range("A1:L1048576");
    let clip = match InternalClip::copy(&mut book, SHEET, hull, shape, false).unwrap() {
        CopyOutcome::Copied(clip) => clip,
        _ => panic!("the copy was refused"),
    };
    let transposed =
        |at: &str| refusal(&clip, SHEET, cell(at), Orientation::Transposed, no_merges());
    assert_eq!(transposed("C20"), None);
    assert_eq!(transposed("J20"), Some(Refusal::TransposeBlocked));
}

#[test]
fn a_wide_block_transposed_must_fit_as_a_tall_one() {
    let mut book = Workbook::new_empty().unwrap();
    let clip = copy(&mut book, "A1:D1", &[], false);
    assert_eq!(clip.pasted_size(Orientation::Transposed), (4, 1));
    assert_eq!(
        refusal(
            &clip,
            SHEET,
            cell("F1048574"),
            Orientation::Transposed,
            no_merges()
        ),
        Some(Refusal::PastSheetEdge)
    );
    assert_eq!(
        refusal(
            &clip,
            SHEET,
            cell("F1048573"),
            Orientation::Transposed,
            no_merges()
        ),
        None
    );
}

#[test]
fn a_transposed_paste_over_its_own_source_is_refused_but_not_on_another_sheet() {
    let clip = two_by_two();
    let blocked = |sheet: SheetId, at: &str| {
        refusal(&clip, sheet, cell(at), Orientation::Transposed, no_merges())
    };
    assert_eq!(blocked(SHEET, "B2"), Some(Refusal::TransposeBlocked));
    assert_eq!(blocked(SHEET, "A1"), Some(Refusal::TransposeBlocked));
    assert_eq!(blocked(SHEET, "C1"), None);
    assert_eq!(blocked(SheetId(1), "A1"), None);
    assert_eq!(
        refusal(&clip, SHEET, cell("B2"), Orientation::AsCopied, no_merges()),
        None
    );
}

#[test]
fn a_transposed_paste_touching_merged_cells_is_refused() {
    let clip = two_by_two();
    let target_merge = [range("E5:F5")];
    let source_merge = [range("A1:B1")];
    let at = |origin: &str, merges: Merges<'_>, orientation| {
        refusal(&clip, SHEET, cell(origin), orientation, merges)
    };
    let over_target = Merges {
        source: &[],
        target: &target_merge,
    };
    assert_eq!(
        at("D4", over_target, Orientation::Transposed),
        Some(Refusal::TransposeBlocked)
    );
    assert_eq!(
        at("D4", over_target, Orientation::AsCopied),
        Some(Refusal::Merged(range("E5:F5")))
    );
    assert_eq!(at("H4", over_target, Orientation::Transposed), None);
    let from_merged = Merges {
        source: &source_merge,
        target: &[],
    };
    assert_eq!(
        at("H4", from_merged, Orientation::Transposed),
        Some(Refusal::TransposeBlocked)
    );
}

fn cell_at(row: u32, col: u16) -> CellPos {
    CellPos::new(
        RowIdx::clamped(i64::from(row)),
        ColIdx::clamped(i64::from(col)),
    )
}

fn snapshot(book: &Workbook) -> Vec<(String, String, CellStyle)> {
    (0..14u32)
        .flat_map(|row| (0..14u16).map(move |col| (row, col)))
        .map(|(row, col)| {
            let at = cell_at(row, col);
            let view = book.cell(SHEET, at);
            (book.input(SHEET, at), view.text, view.style)
        })
        .collect()
}

fn input_text() -> impl Strategy<Value = &'static str> {
    prop::sample::select(vec![
        "",
        "1",
        "2.5",
        "text",
        "=A1+1",
        "=B2*2",
        "=$A$1+C3",
        "=SUM(A1:B2)",
    ])
}

fn style_change() -> impl Strategy<Value = Option<StyleChange>> {
    prop::sample::select(vec![
        None,
        Some(StyleChange::Bold(true)),
        Some(StyleChange::Fill(Some(Rgb(0x1F_4E_79)))),
        Some(StyleChange::NumberFormat(NumberFormat::Percent)),
        Some(StyleChange::Borders(BorderPreset::Bottom)),
    ])
}

proptest! {
    #[test]
    fn any_paste_special_followed_by_one_undo_leaves_the_sheet_as_it_was(
        source in prop::collection::vec((input_text(), style_change()), 12),
        target in prop::collection::vec((input_text(), style_change()), 12),
        rows in 1u32..=3,
        cols in 1u16..=4,
        at_row in 0u32..8,
        at_col in 0u16..8,
        content in 0usize..4,
        transposed in any::<bool>(),
    ) {
        let mut book = Workbook::new_empty().unwrap();
        for (origin, cells) in [(cell_at(0, 0), &source), (cell_at(6, 5), &target)] {
            for (index, (input, change)) in cells.iter().enumerate() {
                let index = u32::try_from(index).unwrap();
                let at = cell_at(
                    origin.row.get() + index / 4,
                    origin.col.get() + u16::try_from(index % 4).unwrap(),
                );
                book.set_input(SHEET, at, input).unwrap();
                if let Some(change) = change {
                    book.apply_style(SHEET, Range::single(at), change.clone()).unwrap();
                }
            }
        }
        let block = Range::new(cell_at(0, 0), cell_at(rows - 1, cols - 1));
        let shape = CopyShape::whole(block);
        let clip = match InternalClip::copy(&mut book, SHEET, block, shape, false).unwrap() {
            CopyOutcome::Copied(clip) => clip,
            _ => return Err(TestCaseError::reject("nothing to copy")),
        };
        let content =
            [Content::All, Content::Formulas, Content::Values, Content::Formats][content];
        let orientation = if transposed {
            Orientation::Transposed
        } else {
            Orientation::AsCopied
        };
        let origin = cell_at(at_row, at_col);
        prop_assume!(refusal(&clip, SHEET, origin, orientation, no_merges()).is_none());
        let before = snapshot(&book);
        clip.paste_special(&mut book, SHEET, Range::single(origin), choice(content, orientation)).unwrap();
        book.undo().unwrap();
        prop_assert_eq!(snapshot(&book), before);
    }
}

// B5 holds a value so that every copy of B2:B5 keeps its size.
fn sparse_book() -> Workbook {
    let mut book = Workbook::new_empty().unwrap();
    book.set_input(SHEET, cell("B5"), "x").unwrap();
    book
}

fn target_of(
    clip: &InternalClip,
    selection: &str,
    used_end: &str,
) -> Result<Option<Range>, Refusal> {
    clip.special_target(
        SHEET,
        range(selection),
        cell(used_end),
        Orientation::AsCopied,
        no_merges(),
    )
}

#[test]
fn a_single_copied_cell_fills_any_selection_and_a_block_fills_whole_multiples_of_itself() {
    let mut book = sparse_book();
    let one = copy(&mut book, "B2", &[], false);
    assert_eq!(target_of(&one, "D2:F9", "A1"), Ok(Some(range("D2:F9"))));
    let column = copy(&mut book, "B2:B5", &[], false);
    assert_eq!(target_of(&column, "D2", "A1"), Ok(Some(range("D2:D5"))));
    assert_eq!(target_of(&column, "D2:D5", "A1"), Ok(Some(range("D2:D5"))));
    assert_eq!(target_of(&column, "D2:E9", "A1"), Ok(Some(range("D2:E9"))));
    assert_eq!(
        target_of(&column, "D2:D4", "A1"),
        Err(Refusal::Shape { rows: 4, cols: 1 })
    );
    assert_eq!(
        target_of(&column, "D2:D7", "A1"),
        Err(Refusal::Shape { rows: 4, cols: 1 })
    );
}

#[test]
fn a_whole_column_or_row_is_clipped_to_the_used_range() {
    let mut book = sparse_book();
    let one = copy(&mut book, "B2", &[], false);
    assert_eq!(
        target_of(&one, "D1:D1048576", "E5"),
        Ok(Some(range("D1:D5")))
    );
    assert_eq!(target_of(&one, "A4:XFD4", "E5"), Ok(Some(range("A4:E4"))));
    assert_eq!(target_of(&one, "H1:H1048576", "E5"), Ok(None));
    assert_eq!(target_of(&one, "A8:XFD8", "E5"), Ok(None));
    let pair = copy(&mut book, "B2:B3", &[], false);
    assert_eq!(
        target_of(&pair, "D1:D1048576", "E5"),
        Ok(Some(range("D1:D6")))
    );
}

#[test]
fn a_selection_down_to_the_sheet_edge_is_filled_as_selected() {
    let mut book = sparse_book();
    let one = copy(&mut book, "B2", &[], false);
    // Deliberate: only whole rows and columns are clipped; Excel fills every selected cell.
    assert_eq!(
        target_of(&one, "D8:D1048576", "E5"),
        Ok(Some(range("D8:D1048576")))
    );
}

#[test]
fn a_cut_is_pasted_once_from_the_first_cell_whatever_the_selection() {
    let mut book = sparse_book();
    let clip = copy(&mut book, "B2:B3", &[], true);
    assert_eq!(target_of(&clip, "D2:F9", "A1"), Ok(Some(range("D2:D3"))));
}

#[test]
fn a_selection_that_touches_a_merged_block_is_refused_naming_it() {
    let mut book = sparse_book();
    let clip = copy(&mut book, "B2", &[], false);
    let merged = [range("B3:C6")];
    let merges = Merges {
        source: &[],
        target: &merged,
    };
    let refused = clip.special_target(
        SHEET,
        range("B5:B6"),
        cell("A1"),
        Orientation::AsCopied,
        merges,
    );
    assert_eq!(refused, Err(Refusal::Merged(range("B3:C6"))));
}

fn factor_book() -> Workbook {
    let mut book = Workbook::new_empty().unwrap();
    for (at, input) in [
        ("B2", "1.1"),
        ("D2", "49"),
        ("D3", "19"),
        ("D4", "7.5"),
        ("D5", "3.2"),
    ] {
        book.set_input(SHEET, cell(at), input).unwrap();
    }
    book.apply_style(SHEET, range("B2"), StyleChange::Bold(true))
        .unwrap();
    book
}

fn operation_choice(content: Content, operation: Operation, blanks: Blanks) -> Choice {
    Choice {
        operation,
        blanks,
        ..choice(content, Orientation::AsCopied)
    }
}

fn written(clip: &InternalClip, book: &mut Workbook, target: &str, choice: Choice) -> Written {
    let cancel = std::sync::atomic::AtomicBool::new(false);
    let found = clip
        .losses(book, SHEET, &[range(target)], choice, &cancel)
        .unwrap();
    clip.write(book, SHEET, &[range(target)], choice, &found, &cancel)
        .unwrap()
}

#[test]
fn multiplying_a_column_by_a_copied_factor_with_all_pastes_the_format_too_in_one_step() {
    let mut book = factor_book();
    let clip = copy(&mut book, "B2", &[], false);
    let before = snapshot(&book);
    let outcome = written(
        &clip,
        &mut book,
        "D2:D5",
        operation_choice(Content::All, Operation::Multiply, Blanks::Paste),
    );
    assert_eq!(
        outcome,
        Written::Done {
            text_left: 0,
            wrote: true,
            settled: vec![range("D2:D5")]
        }
    );
    assert_eq!(book.cell(SHEET, cell("D2")).number, Some(49.0 * 1.1));
    assert_eq!(book.cell(SHEET, cell("D5")).number, Some(3.2 * 1.1));
    assert!(book.cell(SHEET, cell("D4")).style.bold);
    book.undo().unwrap();
    assert_eq!(snapshot(&book), before);
}

#[test]
fn values_with_an_operation_keep_the_formats_of_the_target() {
    let mut book = factor_book();
    let clip = copy(&mut book, "B2", &[], false);
    written(
        &clip,
        &mut book,
        "D2:D5",
        operation_choice(Content::Values, Operation::Multiply, Blanks::Paste),
    );
    assert!(!book.cell(SHEET, cell("D4")).style.bold);
}

#[test]
fn skip_blanks_with_values_leaves_the_target_where_the_copy_is_empty() {
    let mut book = factor_book();
    book.set_input(SHEET, cell("B4"), "2").unwrap();
    let clip = copy(&mut book, "B2:B5", &[], false);
    written(
        &clip,
        &mut book,
        "D2:D5",
        operation_choice(Content::Values, Operation::None, Blanks::Skip),
    );
    assert_eq!(
        inputs(&book, &["D2", "D3", "D4", "D5"]),
        ["1.1", "19", "2", "3.2"]
    );
}

#[test]
fn a_write_that_finds_other_losses_than_the_approved_ones_writes_nothing() {
    let mut book = factor_book();
    book.set_input(SHEET, cell("B2"), "0").unwrap();
    let clip = copy(&mut book, "B2", &[], false);
    let choice = operation_choice(Content::All, Operation::Divide, Blanks::Paste);
    let cancel = std::sync::atomic::AtomicBool::new(false);
    let before = snapshot(&book);
    let outcome = clip
        .write(&mut book, SHEET, &[range("D2:D5")], choice, &[], &cancel)
        .unwrap();
    assert!(matches!(outcome, Written::Changed(found) if found.len() == 1 && found[0].count == 4));
    assert_eq!(snapshot(&book), before);
}

#[test]
fn values_pasted_over_a_selection_fill_it_with_the_copied_cell() {
    let mut book = factor_book();
    let clip = copy(&mut book, "B2", &[], false);
    written(
        &clip,
        &mut book,
        "D2:D5",
        operation_choice(Content::Values, Operation::None, Blanks::Paste),
    );
    assert_eq!(
        inputs(&book, &["D2", "D3", "D4", "D5"]),
        ["1.1", "1.1", "1.1", "1.1"]
    );
}

fn written_over(
    clip: &InternalClip,
    book: &mut Workbook,
    targets: &[&str],
    choice: Choice,
) -> Written {
    let targets: Vec<Range> = targets.iter().map(|target| range(target)).collect();
    let cancel = std::sync::atomic::AtomicBool::new(false);
    let found = clip.losses(book, SHEET, &targets, choice, &cancel).unwrap();
    clip.write(book, SHEET, &targets, choice, &found, &cancel)
        .unwrap()
}

#[test]
fn a_fill_over_the_visible_runs_of_a_filtered_selection_leaves_the_hidden_rows_alone() {
    let mut book = factor_book();
    let clip = copy(&mut book, "B2", &[], false);
    let before = snapshot(&book);
    for (content, operation) in [
        (Content::All, Operation::Multiply),
        (Content::Values, Operation::Multiply),
        (Content::Values, Operation::None),
        (Content::Formulas, Operation::None),
        (Content::Formats, Operation::None),
    ] {
        let choice = operation_choice(content, operation, Blanks::Skip);
        written_over(&clip, &mut book, &["D2:D3", "D5"], choice);
        assert_eq!(inputs(&book, &["D4"]), ["7.5"], "{content:?} {operation:?}");
        assert!(!book.cell(SHEET, cell("D4")).style.bold);
        book.undo().unwrap();
        assert_eq!(snapshot(&book), before, "{content:?} {operation:?}");
    }
}

#[test]
fn multiplying_only_the_visible_rows_is_one_undo_step_and_warns_over_all_of_them() {
    let mut book = factor_book();
    book.set_input(SHEET, cell("B2"), "0").unwrap();
    let clip = copy(&mut book, "B2", &[], false);
    let choice = operation_choice(Content::Values, Operation::Divide, Blanks::Paste);
    let cancel = std::sync::atomic::AtomicBool::new(false);
    let targets = [range("D2:D3"), range("D5")];
    let found = clip
        .losses(&book, SHEET, &targets, choice, &cancel)
        .unwrap();
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].count, 3);
    assert_eq!(found[0].first, [cell("D2"), cell("D3"), cell("D5")]);
    let stale = clip
        .write(&mut book, SHEET, &targets, choice, &[], &cancel)
        .unwrap();
    assert!(matches!(stale, Written::Changed(_)));
    let before = snapshot(&book);
    clip.write(&mut book, SHEET, &targets, choice, &found, &cancel)
        .unwrap();
    assert_eq!(
        [
            book.cell(SHEET, cell("D2")).text,
            book.cell(SHEET, cell("D4")).text,
            book.cell(SHEET, cell("D5")).text
        ],
        ["#DIV/0!", "7.5", "#DIV/0!"]
    );
    book.undo().unwrap();
    assert_eq!(snapshot(&book), before);
}

#[test]
fn a_cancel_after_the_first_run_takes_every_run_back_and_leaves_no_step_of_the_paste() {
    let mut book = factor_book();
    let clip = copy(&mut book, "B2", &[], false);
    whole_history::fill(&mut book);
    let before = snapshot(&book);
    let choice = operation_choice(Content::All, Operation::Multiply, Blanks::Paste);
    let cancel = std::sync::atomic::AtomicBool::new(false);
    let targets = [range("D2:D3"), range("D5")];
    let found = clip
        .losses(&book, SHEET, &targets, choice, &cancel)
        .unwrap();
    let paste = Paste {
        targets: &targets,
        choice,
        approved: &found,
    };
    let outcome = clip.write_runs(&mut book, SHEET, paste, &cancel, |written| {
        if written == 1 {
            cancel.store(true, std::sync::atomic::Ordering::SeqCst);
        }
    });
    assert!(
        matches!(outcome, Err(EngineError::Cancelled)),
        "{outcome:?}"
    );
    assert_eq!(snapshot(&book), before);
    whole_history::assert_whole(&mut book);
    // The next undo takes back the edit before the paste, not a half paste.
    book.undo().unwrap();
    assert!(!book.cell(SHEET, cell("B2")).style.bold);
    assert_eq!(
        inputs(&book, &["D2", "D3", "D4", "D5"]),
        ["49", "19", "7.5", "3.2"]
    );
}

#[test]
fn a_paste_of_several_blocks_that_one_refuses_writes_none() {
    let mut book = book_with(&[
        ("A1", "Key"),
        ("A2", "x"),
        ("A3", "x"),
        ("A4", "y"),
        ("B1", "Number"),
        ("B3", "20"),
        ("B4", "30"),
        ("E1", "7"),
        ("E3", "9"),
    ]);
    book.toggle_auto_filter(SHEET, range("A1:B4")).unwrap();
    let only_x = zenkai_types::ShownValues {
        values: vec!["x".to_string()],
        blanks: false,
    };
    book.set_column_filter(SHEET, ColIdx::clamped(0), Some(only_x))
        .unwrap();
    let (before, depth) = (snapshot(&book), book.undo_depth());
    // E1 lands on B3 and E3 on B4, which the filter hides.
    let clip = copy(&mut book, "E1:E3", &[1], false);
    let special = clip.paste_special(
        &mut book,
        SHEET,
        range("B3"),
        choice(Content::All, Orientation::AsCopied),
    );
    let plain = clip.paste(&mut book, SHEET, cell("B3"));
    for pasted in [special, plain] {
        assert!(
            matches!(&pasted, Err(EngineError::FilteredPaste)),
            "{pasted:?}"
        );
    }
    assert_eq!(snapshot(&book), before);
    assert_eq!(book.undo_depth(), depth);
}

// The cell is copied from D2 (D5 in one test), inside the filtered D2:D9 it is pasted over;
// rows 4, 6 and 8 are hidden.
const RUNS_OVER_THE_SOURCE: [&str; 4] = ["D2:D3", "D5", "D7", "D9"];

fn book_with(cells: &[(&str, &str)]) -> Workbook {
    let mut book = Workbook::new_empty().unwrap();
    for (at, input) in cells {
        book.set_input(SHEET, cell(at), input).unwrap();
    }
    book
}

fn filtered_book(factor: &str) -> Workbook {
    let mut book = book_with(&[
        ("A2", "5"),
        ("D2", factor),
        ("D3", "10"),
        ("D4", "40"),
        ("D5", "20"),
        ("D6", "60"),
        ("D7", "30"),
        ("D8", "80"),
        ("D9", "45"),
    ]);
    book.apply_style(SHEET, range("D2"), StyleChange::Bold(true))
        .unwrap();
    book
}

fn numbers(book: &Workbook, cells: &[&str]) -> Vec<Option<f64>> {
    cells
        .iter()
        .map(|at| book.cell(SHEET, cell(at)).number)
        .collect()
}

#[test]
fn every_visible_run_takes_the_copied_value_when_the_first_run_covers_the_source() {
    let results = [
        (Operation::Add, [10.0, 15.0, 25.0, 35.0, 50.0]),
        (Operation::Subtract, [0.0, 5.0, 15.0, 25.0, 40.0]),
        (Operation::Multiply, [25.0, 50.0, 100.0, 150.0, 225.0]),
        (Operation::Divide, [1.0, 2.0, 4.0, 6.0, 9.0]),
    ];
    for factor in ["5", "=A2*1"] {
        for content in [Content::All, Content::Formulas, Content::Values] {
            for (operation, expected) in results {
                let case = format!("{factor} {content:?} {operation:?}");
                let mut book = filtered_book(factor);
                let clip = copy(&mut book, "D2", &[], false);
                let before = snapshot(&book);
                let choice = operation_choice(content, operation, Blanks::Paste);
                written_over(&clip, &mut book, &RUNS_OVER_THE_SOURCE, choice);
                assert_eq!(
                    numbers(&book, &["D2", "D3", "D5", "D7", "D9"]),
                    expected.map(Some),
                    "{case}"
                );
                assert_eq!(inputs(&book, &["D4", "D6", "D8"]), ["40", "60", "80"]);
                assert_eq!(
                    book.input(SHEET, cell("D2")).starts_with('='),
                    factor != "5",
                    "{case}"
                );
                assert_eq!(
                    book.cell(SHEET, cell("D9")).style.bold,
                    content == Content::All,
                    "{case}"
                );
                book.undo().unwrap();
                assert_eq!(snapshot(&book), before, "{case}");
            }
        }
    }
}

#[test]
fn a_plain_paste_over_runs_that_cover_the_source_takes_the_copied_cell_for_each() {
    let formulas = ["=A2*2", "=A3*2", "=A5*2", "=A9*2"];
    for (content, expected, bold) in [
        (Content::All, formulas, true),
        (Content::Formulas, formulas, false),
        (Content::Values, ["10"; 4], false),
        (Content::Formats, ["=A2*2", "10", "20", "45"], true),
    ] {
        for blanks in [Blanks::Paste, Blanks::Skip] {
            let mut book = filtered_book("=A2*2");
            let clip = copy(&mut book, "D2", &[], false);
            let before = snapshot(&book);
            let choice = operation_choice(content, Operation::None, blanks);
            written_over(&clip, &mut book, &RUNS_OVER_THE_SOURCE, choice);
            assert_eq!(
                inputs(&book, &["D2", "D3", "D5", "D9"]),
                expected,
                "{content:?} {blanks:?}"
            );
            assert_eq!(
                book.cell(SHEET, cell("D9")).style.bold,
                bold,
                "{content:?} {blanks:?}"
            );
            book.undo().unwrap();
            assert_eq!(snapshot(&book), before, "{content:?} {blanks:?}");
        }
    }
}

// D5 holds =D2+1: the first run changes D2, so D5 computes to something else before the
// second run. Values replaces D5; an operation wraps it and it follows the new D2.
#[test]
fn a_source_formula_that_reads_an_earlier_run_keeps_its_copied_value_for_the_later_runs() {
    for (operation, expected) in [
        (Operation::None, [5.0, 5.0, 5.0, 5.0]),
        (Operation::Multiply, [20.0, 50.0, 105.0, 150.0]),
    ] {
        let mut book = filtered_book("4");
        book.set_input(SHEET, cell("D5"), "=D2+1").unwrap();
        let clip = copy(&mut book, "D5", &[], false);
        let before = snapshot(&book);
        let choice = operation_choice(Content::Values, operation, Blanks::Paste);
        written_over(&clip, &mut book, &RUNS_OVER_THE_SOURCE, choice);
        assert_eq!(
            numbers(&book, &["D2", "D3", "D5", "D7"]),
            expected.map(Some),
            "{operation:?}"
        );
        book.undo().unwrap();
        assert_eq!(snapshot(&book), before, "{operation:?}");
    }
}

#[test]
fn the_losses_warned_about_are_the_ones_written_when_the_source_itself_becomes_an_error() {
    let mut book = filtered_book("1e200");
    for (at, input) in [("D3", "1e200"), ("D5", "0"), ("D7", "0"), ("D9", "0")] {
        book.set_input(SHEET, cell(at), input).unwrap();
    }
    let clip = copy(&mut book, "D2", &[], false);
    let choice = operation_choice(Content::Values, Operation::Multiply, Blanks::Paste);
    let cancel = std::sync::atomic::AtomicBool::new(false);
    let targets = RUNS_OVER_THE_SOURCE.map(range);
    let found = clip
        .losses(&book, SHEET, &targets, choice, &cancel)
        .unwrap();
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].count, 2);
    assert_eq!(found[0].first, [cell("D2"), cell("D3")]);
    clip.write(&mut book, SHEET, &targets, choice, &found, &cancel)
        .unwrap();
    let shown = ["D2", "D3", "D5", "D7", "D9"].map(|at| book.cell(SHEET, cell(at)).text);
    assert_eq!(shown, ["#NUM!", "#NUM!", "0", "0", "0"]);
}

#[test]
fn a_cancel_after_the_run_that_covers_the_source_restores_the_source_too() {
    for factor in ["5", "=A2*1"] {
        let mut book = filtered_book(factor);
        let clip = copy(&mut book, "D2", &[], false);
        let before = snapshot(&book);
        let choice = operation_choice(Content::All, Operation::Multiply, Blanks::Paste);
        let cancel = std::sync::atomic::AtomicBool::new(false);
        let targets = RUNS_OVER_THE_SOURCE.map(range);
        let paste = Paste {
            targets: &targets,
            choice,
            approved: &[],
        };
        let outcome = clip.write_runs(&mut book, SHEET, paste, &cancel, |written| {
            if written == 2 {
                cancel.store(true, std::sync::atomic::Ordering::SeqCst);
            }
        });
        assert!(
            matches!(outcome, Err(EngineError::Cancelled)),
            "{outcome:?}"
        );
        assert_eq!(snapshot(&book), before, "{factor}");
    }
}

#[test]
fn a_block_tiled_over_a_target_that_contains_it_repeats_the_copied_block() {
    let tiled = ["10", "20", "10", "20", "10", "20"];
    let added = ["11", "30", "30", "24", "15", "26"];
    let multiplied = ["10", "200", "200", "80", "50", "120"];
    for (content, operation, expected) in [
        (Content::All, Operation::None, tiled),
        (Content::Formulas, Operation::None, tiled),
        (Content::Values, Operation::None, tiled),
        (Content::All, Operation::Add, added),
        (Content::Values, Operation::Multiply, multiplied),
    ] {
        let mut book = book_with(&[
            ("D2", "1"),
            ("D3", "10"),
            ("D4", "20"),
            ("D5", "4"),
            ("D6", "5"),
            ("D7", "6"),
        ]);
        let clip = copy(&mut book, "D3:D4", &[], false);
        let before = snapshot(&book);
        let choice = operation_choice(content, operation, Blanks::Paste);
        written(&clip, &mut book, "D2:D7", choice);
        assert_eq!(
            inputs(&book, &["D2", "D3", "D4", "D5", "D6", "D7"]),
            expected,
            "{content:?} {operation:?}"
        );
        book.undo().unwrap();
        assert_eq!(snapshot(&book), before, "{content:?} {operation:?}");
    }
}

#[test]
fn the_values_of_texts_stay_the_same_texts_under_any_format_of_the_target() {
    const TEXTS: [&str; 6] = ["00123", "+5", "TRUE", "=1+1", "'x", "007"];
    let mut book = Workbook::new_empty().unwrap();
    let rows: Vec<Vec<String>> = ["'00123", "'+5", "'TRUE", "'=1+1", "''x", "=\"00\"&\"7\""]
        .iter()
        .map(|input| vec![(*input).to_string()])
        .collect();
    book.set_inputs(SHEET, CellPos::default(), &rows).unwrap();
    book.set_number_format(SHEET, range("D1:D6"), "@").unwrap();
    book.set_number_format(SHEET, range("F3"), "@").unwrap();
    let clip = copy(&mut book, "A1:A6", &[], false);
    for (target, orientation) in [
        ("C1:C6", Orientation::AsCopied),
        ("D1:D6", Orientation::AsCopied),
        ("E3:J3", Orientation::Transposed),
    ] {
        clip.paste_special(
            &mut book,
            SHEET,
            range(target),
            choice(Content::Values, orientation),
        )
        .unwrap();
        for (pos, text) in range(target).positions().zip(TEXTS) {
            let pasted = book.cell(SHEET, pos);
            assert_eq!(pasted.kind, ValueKind::Text, "{target}: {text}");
            assert_eq!(pasted.text, text, "{target}");
        }
    }
}

#[test]
fn the_values_of_a_text_stay_a_text_over_a_selection_and_with_skip_blanks() {
    for (blanks, target) in [(Blanks::Paste, "C1:C3"), (Blanks::Skip, "C1")] {
        for text in ["00123", "+5", "TRUE", "=1+1", "'x"] {
            let mut book = Workbook::new_empty().unwrap();
            book.set_input(SHEET, cell("A1"), &format!("'{text}"))
                .unwrap();
            book.set_number_format(SHEET, range("C2"), "@").unwrap();
            let clip = copy(&mut book, "A1", &[], false);
            written(
                &clip,
                &mut book,
                target,
                operation_choice(Content::Values, Operation::None, blanks),
            );
            for pos in range(target).positions() {
                let pasted = book.cell(SHEET, pos);
                assert_eq!(pasted.kind, ValueKind::Text, "{pos}: {text}");
                assert_eq!(pasted.text, text, "{pos}");
            }
        }
    }
}

#[test]
fn a_logical_value_stays_one_in_a_paste_of_values() {
    for target in ["C1", "C1:C3"] {
        let mut book = Workbook::new_empty().unwrap();
        book.set_input(SHEET, cell("A1"), "TRUE").unwrap();
        let expected = book.cell(SHEET, cell("A1"));
        assert_ne!(expected.kind, ValueKind::Text);
        let clip = copy(&mut book, "A1", &[], false);
        written(
            &clip,
            &mut book,
            target,
            operation_choice(Content::Values, Operation::None, Blanks::Paste),
        );
        for pos in range(target).positions() {
            assert_eq!(book.cell(SHEET, pos).kind, expected.kind, "{pos}");
        }
    }
}

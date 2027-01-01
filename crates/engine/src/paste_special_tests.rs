use proptest::prelude::*;
use zenkai_types::{
    BorderPreset, CellPos, CellStyle, ColIdx, NumberFormat, Range, Rgb, RowIdx, SheetId,
    StyleChange, Underline,
};

use crate::error::EngineError;
use crate::paste_special::{Blanks, Orientation, PasteContent};
use crate::workbook::{Copied, Engine, Workbook, col_i32, row_i32};

const SHEET: SheetId = SheetId(0);
const BLUE: Rgb = Rgb(0x1F_4E_79);
const LIGHT_BLUE: Rgb = Rgb(0x2E_75_B6);

fn pos(a1: &str) -> CellPos {
    CellPos::parse_a1(a1).unwrap()
}

fn range(a1: &str) -> Range {
    Range::parse_a1(a1).unwrap()
}

// B2:C3 holds quantities in bold blue and totals as currency, the block of the design:
//   B2 12   C2 =B2*49      B3 30   C3 =B3*19
fn order_book() -> Workbook {
    let mut book = Workbook::new_empty().unwrap();
    for (cell, input) in [
        ("B2", "12"),
        ("C2", "=B2*49"),
        ("B3", "30"),
        ("C3", "=B3*19"),
    ] {
        book.set_input(SHEET, pos(cell), input).unwrap();
    }
    for quantity in ["B2", "B3"] {
        book.apply_style(SHEET, range(quantity), StyleChange::Bold(true))
            .unwrap();
        book.apply_style(SHEET, range(quantity), StyleChange::Fill(Some(BLUE)))
            .unwrap();
    }
    for total in ["C2", "C3"] {
        book.apply_style(
            SHEET,
            range(total),
            StyleChange::NumberFormat(NumberFormat::Currency),
        )
        .unwrap();
        book.apply_style(SHEET, range(total), StyleChange::Fill(Some(LIGHT_BLUE)))
            .unwrap();
    }
    book
}

fn paste(
    book: &mut Workbook,
    copied: &Copied,
    at: &str,
    content: PasteContent,
    orientation: Orientation,
) -> Result<(), EngineError> {
    book.paste_special(
        SHEET,
        Range::single(pos(at)),
        copied,
        content,
        orientation,
        Blanks::Paste,
    )
    .map(|_| ())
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

fn style(book: &Workbook, cell: &str) -> CellStyle {
    book.cell(SHEET, pos(cell)).style
}

fn with_existing_targets(book: &mut Workbook) {
    for (cell, input) in [("E2", "7"), ("F2", "old"), ("E3", "9")] {
        book.set_input(SHEET, pos(cell), input).unwrap();
    }
    book.apply_style(SHEET, range("E2"), StyleChange::Italic(true))
        .unwrap();
    book.apply_style(SHEET, range("F2"), StyleChange::Underline(true))
        .unwrap();
}

#[test]
fn all_pastes_formulas_shifted_and_every_format() {
    let mut book = order_book();
    with_existing_targets(&mut book);
    let copied = book.copy(SHEET, range("B2:C3")).unwrap();
    paste(
        &mut book,
        &copied,
        "E2",
        PasteContent::All,
        Orientation::AsCopied,
    )
    .unwrap();
    assert_eq!(
        inputs(&book, &["E2", "F2", "E3", "F3"]),
        ["12", "=E2*49", "30", "=E3*19"]
    );
    assert_eq!(
        shown(&book, &["E2", "F2", "E3", "F3"]),
        ["12", "$588.00", "30", "$570.00"]
    );
    assert_eq!(style(&book, "E2"), style(&book, "B2"));
    assert_eq!(style(&book, "F2"), style(&book, "C2"));
    assert!(!style(&book, "E2").italic);
    assert_eq!(style(&book, "F2").underline, Underline::None);
}

#[test]
fn formulas_pastes_the_shifted_formulas_and_keeps_the_target_formats() {
    let mut book = order_book();
    with_existing_targets(&mut book);
    let copied = book.copy(SHEET, range("B2:C3")).unwrap();
    paste(
        &mut book,
        &copied,
        "E2",
        PasteContent::Formulas,
        Orientation::AsCopied,
    )
    .unwrap();
    assert_eq!(
        inputs(&book, &["E2", "F2", "E3", "F3"]),
        ["12", "=E2*49", "30", "=E3*19"]
    );
    assert_eq!(
        shown(&book, &["E2", "F2", "E3", "F3"]),
        ["12", "588", "30", "570"]
    );
    let italic = style(&book, "E2");
    assert!(italic.italic && !italic.bold && italic.fill.is_none());
    let underlined = style(&book, "F2");
    assert_eq!(underlined.underline, Underline::Single);
    assert!(underlined.fill.is_none());
    assert_eq!(underlined.num_fmt, style(&book, "F3").num_fmt);
    assert_eq!(style(&book, "F3").fill, None);
}

#[test]
fn formats_pastes_the_styles_and_keeps_the_target_contents() {
    let mut book = order_book();
    with_existing_targets(&mut book);
    let copied = book.copy(SHEET, range("B2:C3")).unwrap();
    paste(
        &mut book,
        &copied,
        "E2",
        PasteContent::Formats,
        Orientation::AsCopied,
    )
    .unwrap();
    assert_eq!(
        inputs(&book, &["E2", "F2", "E3", "F3"]),
        ["7", "old", "9", ""]
    );
    let first = style(&book, "E2");
    assert!(first.bold && !first.italic);
    assert_eq!(first.fill, Some(BLUE));
    let total = style(&book, "F2");
    assert_eq!(total.fill, Some(LIGHT_BLUE));
    assert_eq!(total.num_fmt, "$#,##0.00");
    assert_eq!(total.underline, Underline::None);
    assert_eq!(style(&book, "F3"), style(&book, "C3"));
    assert_eq!(book.cell(SHEET, pos("E3")).text, "9");
}

#[test]
fn a_formats_paste_keeps_a_formula_in_the_target_untouched() {
    let mut book = order_book();
    book.set_input(SHEET, pos("E2"), "=A1+B2").unwrap();
    let copied = book.copy(SHEET, range("B2:C3")).unwrap();
    paste(
        &mut book,
        &copied,
        "E2",
        PasteContent::Formats,
        Orientation::AsCopied,
    )
    .unwrap();
    assert_eq!(book.input(SHEET, pos("E2")), "=A1+B2");
}

#[test]
fn transposing_swaps_rows_and_columns_and_the_offsets_of_relative_references() {
    let mut book = order_book();
    let copied = book.copy(SHEET, range("B2:C3")).unwrap();
    paste(
        &mut book,
        &copied,
        "E2",
        PasteContent::All,
        Orientation::Transposed,
    )
    .unwrap();
    // C2 read the cell one column to its left; its transposed copy at E3 reads the one
    // cell above it. C3 lands at F3 and reads F2.
    assert_eq!(
        inputs(&book, &["E2", "F2", "E3", "F3"]),
        ["12", "30", "=E2*49", "=F2*19"]
    );
    assert_eq!(
        shown(&book, &["E2", "F2", "E3", "F3"]),
        ["12", "30", "$588.00", "$570.00"]
    );
    assert_eq!(style(&book, "E3"), style(&book, "C2"));
    assert_eq!(style(&book, "F2"), style(&book, "B3"));
}

#[test]
fn transposing_leaves_absolute_references_and_mirrors_the_other_ones() {
    let mut book = Workbook::new_empty().unwrap();
    book.set_input(SHEET, pos("C2"), "=A1+B2+$A$1+SUM(A1:B2)")
        .unwrap();
    book.set_input(SHEET, pos("B2"), "1").unwrap();
    let copied = book.copy(SHEET, range("B2:C3")).unwrap();
    paste(
        &mut book,
        &copied,
        "E2",
        PasteContent::Formulas,
        Orientation::Transposed,
    )
    .unwrap();
    // At C2: A1 is (-1, -2) and B2 is (0, -1). Moved to E3 they are (-2, -1), D1, and
    // (-1, 0), E2; $A$1 stays; the range corners swap the same way.
    assert_eq!(book.input(SHEET, pos("E3")), "=D1+E2+$A$1+SUM(D1:E2)");
}

#[test]
fn a_single_row_pastes_as_a_column_and_back() {
    let mut book = Workbook::new_empty().unwrap();
    for (cell, input) in [("A1", "1"), ("B1", "=A1+1"), ("C1", "=B1+1")] {
        book.set_input(SHEET, pos(cell), input).unwrap();
    }
    let row = book.copy(SHEET, range("A1:C1")).unwrap();
    paste(
        &mut book,
        &row,
        "A3",
        PasteContent::All,
        Orientation::Transposed,
    )
    .unwrap();
    assert_eq!(
        inputs(&book, &["A3", "A4", "A5", "B3"]),
        ["1", "=A3+1", "=A4+1", ""]
    );
    assert_eq!(shown(&book, &["A3", "A4", "A5"]), ["1", "2", "3"]);
    let column = book.copy(SHEET, range("A3:A5")).unwrap();
    paste(
        &mut book,
        &column,
        "D1",
        PasteContent::All,
        Orientation::Transposed,
    )
    .unwrap();
    assert_eq!(inputs(&book, &["D1", "E1", "F1"]), ["1", "=D1+1", "=E1+1"]);
}

#[test]
fn transposing_swaps_the_border_sides() {
    let mut book = Workbook::new_empty().unwrap();
    book.set_input(SHEET, pos("A1"), "x").unwrap();
    book.apply_style(
        SHEET,
        range("A1"),
        StyleChange::Borders(BorderPreset::Bottom),
    )
    .unwrap();
    let copied = book.copy(SHEET, range("A1")).unwrap();
    paste(
        &mut book,
        &copied,
        "C3",
        PasteContent::All,
        Orientation::Transposed,
    )
    .unwrap();
    let moved = style(&book, "C3");
    assert!(moved.border_right && !moved.border_bottom);
}

#[test]
fn each_option_is_one_undo_step_and_redo_brings_it_back() {
    for content in [
        PasteContent::All,
        PasteContent::Formulas,
        PasteContent::Formats,
    ] {
        for orientation in [Orientation::AsCopied, Orientation::Transposed] {
            let mut book = order_book();
            with_existing_targets(&mut book);
            let copied = book.copy(SHEET, range("B2:C3")).unwrap();
            let before = snapshot(&book);
            paste(&mut book, &copied, "E2", content, orientation).unwrap();
            let after = snapshot(&book);
            assert_ne!(before, after, "{content:?} {orientation:?} changed nothing");
            book.undo().unwrap();
            assert_eq!(snapshot(&book), before, "{content:?} {orientation:?}");
            book.redo().unwrap();
            assert_eq!(snapshot(&book), after, "{content:?} {orientation:?}");
        }
    }
}

#[test]
fn skipping_blanks_in_a_single_block_is_one_undo_step() {
    let mut book = Workbook::new_empty().unwrap();
    for (cell, input) in [("B1", "1"), ("C1", "2"), ("F1", "old")] {
        book.set_input(SHEET, pos(cell), input).unwrap();
    }
    let copied = book.copy(SHEET, range("A1:C1")).unwrap();
    let before = snapshot(&book);
    book.paste_special(
        SHEET,
        Range::single(pos("E1")),
        &copied,
        PasteContent::All,
        Orientation::AsCopied,
        Blanks::Skip,
    )
    .unwrap();
    assert_eq!(inputs(&book, &["E1", "F1", "G1"]), ["", "1", "2"]);
    let after = snapshot(&book);
    book.undo().unwrap();
    assert_eq!(snapshot(&book), before);
    book.redo().unwrap();
    assert_eq!(snapshot(&book), after);
}

// Written cell by cell, the undo step would hold a text and a style for each cell.
#[test]
fn one_formula_pasted_over_a_column_is_one_formula_in_the_undo_history() {
    const ROWS: usize = 6_000;
    for (content, blanks) in [
        (PasteContent::Formulas, Blanks::Paste),
        (PasteContent::Formulas, Blanks::Skip),
        (PasteContent::All, Blanks::Skip),
    ] {
        let mut book = Workbook::new_empty().unwrap();
        for (cell, input) in [("A1", "4"), ("A6000", "9"), ("B1", "=A1*2")] {
            book.set_input(SHEET, pos(cell), input).unwrap();
        }
        book.apply_style(SHEET, range("B1"), StyleChange::Bold(true))
            .unwrap();
        let copied = book.copy(SHEET, range("B1")).unwrap();
        let (depth, bytes) = (book.undo_depth(), book.undo_history_bytes());
        let written = book
            .paste_special(
                SHEET,
                range(&format!("D1:D{ROWS}")),
                &copied,
                content,
                Orientation::AsCopied,
                blanks,
            )
            .unwrap();
        assert_eq!(written, [range("D1:D6000")], "{content:?} {blanks:?}");
        assert_eq!(book.undo_depth(), depth + 1);
        let step = book.undo_history_bytes() - bytes;
        assert!(step < ROWS, "{content:?} {blanks:?}: {step} bytes");
        let cells = ["D1", "D2", "D6000"];
        let formulas = ["=C1*2", "=C2*2", "=C6000*2"];
        assert_eq!(inputs(&book, &cells), formulas);
        assert_eq!(style(&book, "D6000").bold, content == PasteContent::All);
        book.undo().unwrap();
        assert_eq!(inputs(&book, &cells), [""; 3]);
        assert!(!style(&book, "D6000").bold);
        book.redo().unwrap();
        assert_eq!(inputs(&book, &cells), formulas);
    }
}

// A file can hold a formula whose format has a quote prefix; sharing it would drop the prefix.
#[test]
fn a_formula_with_a_quote_prefix_keeps_it_in_every_cell_it_is_pasted_on() {
    let quoted = |book: &Workbook, cells: &[&str]| -> Vec<bool> {
        let model = book.model.get_model();
        let of = |cell: &&str| {
            let at = pos(cell);
            let style = model.get_style_for_cell(0, row_i32(at.row), col_i32(at.col));
            style.unwrap().quote_prefix
        };
        cells.iter().map(of).collect()
    };
    let mut source = rust_xlsxwriter::Workbook::new();
    let sheet = source.add_worksheet();
    sheet.write_number(0, 0, 4).unwrap();
    let format = rust_xlsxwriter::Format::new().set_quote_prefix();
    sheet
        .write_formula_with_format(0, 1, "=A1*2", &format)
        .unwrap();
    let bytes = source.save_to_buffer().unwrap();
    let cells = ["D1", "D2", "D3"];
    for (content, blanks) in [
        (PasteContent::Formulas, Blanks::Paste),
        (PasteContent::Formulas, Blanks::Skip),
        (PasteContent::All, Blanks::Skip),
    ] {
        let paste = |targets: &[&str]| {
            let mut book = Workbook::from_xlsx_bytes(&bytes, "quoted").unwrap();
            assert_eq!(quoted(&book, &["B1"]), [true]);
            let copied = book.copy(SHEET, range("B1")).unwrap();
            for target in targets {
                book.paste_special(
                    SHEET,
                    range(target),
                    &copied,
                    content,
                    Orientation::AsCopied,
                    blanks,
                )
                .unwrap();
            }
            book
        };
        let (once, each) = (paste(&["D1:D3"]), paste(&cells));
        assert_eq!(quoted(&once, &cells), [true; 3], "{content:?} {blanks:?}");
        assert_eq!(quoted(&each, &cells), [true; 3], "{content:?} {blanks:?}");
        assert_eq!(snapshot(&once), snapshot(&each), "{content:?} {blanks:?}");
        assert_eq!(inputs(&once, &cells), ["=C1*2", "=C2*2", "=C3*2"]);
    }
}

#[test]
fn a_paste_refused_after_its_first_cells_takes_them_back() {
    let mut book = Workbook::new_empty().unwrap();
    for (cell, input) in [("B1", "1"), ("B3", "3"), ("E1", "old"), ("G1", "=E1&E2")] {
        book.set_input(SHEET, pos(cell), input).unwrap();
    }
    // An array over E3:E4, which neither paste covers whole.
    book.model
        .set_user_array_formula(0, 3, 5, 1, 2, "=B1:B2*2")
        .unwrap();
    book.set_input(SHEET, pos("H1"), "undone").unwrap();
    book.undo().unwrap();
    let before = snapshot(&book);
    let depth = book.undo_depth();
    for (source, target, blanks) in [
        ("B1:B3", "E1", Blanks::Skip),
        ("B1", "E1:E3", Blanks::Paste),
        ("B1", "E1:E3", Blanks::Skip),
    ] {
        let copied = book.copy(SHEET, range(source)).unwrap();
        let pasted = book.paste_special(
            SHEET,
            range(target),
            &copied,
            PasteContent::All,
            Orientation::AsCopied,
            blanks,
        );
        assert!(
            matches!(&pasted, Err(EngineError::ArrayCellsKept)),
            "{pasted:?}"
        );
        assert_eq!(snapshot(&book), before, "{source} {blanks:?}");
        assert_eq!(book.undo_depth(), depth);
    }
    book.redo().unwrap();
    assert_eq!(book.input(SHEET, pos("H1")), "undone");
}

// D1 spills into E1 before E1 is pasted, and the array over F1:F2 then refuses the third cell.
#[test]
fn a_refused_paste_leaves_no_value_of_a_spill_it_took_back() {
    let mut book = Workbook::new_empty().unwrap();
    book.set_input(SHEET, pos("D6"), "=SEQUENCE(1,2)").unwrap();
    book.model
        .set_user_array_formula(0, 1, 6, 1, 2, "=SEQUENCE(2)")
        .unwrap();
    let (before, end) = (snapshot(&book), book.used_end(SHEET));
    let copied = book.copy(SHEET, range("D6")).unwrap();
    let pasted = book.paste_special(
        SHEET,
        range("D1:F1"),
        &copied,
        PasteContent::All,
        Orientation::AsCopied,
        Blanks::Paste,
    );
    assert!(
        matches!(&pasted, Err(EngineError::ArrayCellsKept)),
        "{pasted:?}"
    );
    assert_eq!(snapshot(&book), before);
    assert_eq!(book.used_end(SHEET), end);
}

#[test]
fn a_paste_past_the_sheet_edge_is_refused_and_writes_nothing() {
    let mut book = order_book();
    let copied = book.copy(SHEET, range("B2:C3")).unwrap();
    let before = snapshot(&book);
    for (at, orientation) in [
        ("XFD1", Orientation::AsCopied),
        ("A1048576", Orientation::Transposed),
        ("XFD1", Orientation::Transposed),
    ] {
        for content in [
            PasteContent::All,
            PasteContent::Formulas,
            PasteContent::Formats,
        ] {
            if content == PasteContent::All && orientation == Orientation::AsCopied {
                continue;
            }
            let outcome = paste(&mut book, &copied, at, content, orientation);
            assert!(
                matches!(outcome, Err(EngineError::PastSheetEdge)),
                "{at} {content:?} {orientation:?}: {outcome:?}"
            );
        }
    }
    assert_eq!(snapshot(&book), before);
}

type Snapshot = Vec<(String, String, CellStyle)>;

fn snapshot(book: &Workbook) -> Snapshot {
    (1..=14u32)
        .flat_map(|row| (1..=14u16).map(move |col| (row, col)))
        .map(|(row, col)| {
            let at = cell_at(row - 1, col - 1);
            let cell = book.cell(SHEET, at);
            (book.input(SHEET, at), cell.text, cell.style)
        })
        .collect()
}

fn cell_input() -> impl Strategy<Value = &'static str> {
    prop::sample::select(vec![
        "",
        "1",
        "2.5",
        "text",
        "=A1+1",
        "=B2*2",
        "=$A$1+C3",
        "=SUM(A1:B2)",
        "'=1",
    ])
}

fn cell_style() -> impl Strategy<Value = Option<StyleChange>> {
    prop::sample::select(vec![
        None,
        Some(StyleChange::Bold(true)),
        Some(StyleChange::Italic(true)),
        Some(StyleChange::Fill(Some(BLUE))),
        Some(StyleChange::NumberFormat(NumberFormat::Percent)),
        Some(StyleChange::Borders(BorderPreset::Bottom)),
    ])
}

proptest! {
    #[test]
    fn a_paste_special_followed_by_undo_leaves_the_sheet_as_it_was(
        source in prop::collection::vec((cell_input(), cell_style()), 12),
        target in prop::collection::vec((cell_input(), cell_style()), 12),
        rows in 1u32..=3,
        cols in 1u16..=4,
        at_row in 1u32..=8,
        at_col in 1u16..=8,
        which in 0usize..6,
        skip in any::<bool>(),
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
        let copied = book.copy(SHEET, block).unwrap();
        let content = [PasteContent::All, PasteContent::Formulas, PasteContent::Formats][which % 3];
        let orientation = if which < 3 { Orientation::AsCopied } else { Orientation::Transposed };
        let before = snapshot(&book);
        let pasted = book.paste_special(SHEET, Range::single(cell_at(at_row - 1, at_col - 1)), &copied, content, orientation, if skip { Blanks::Skip } else { Blanks::Paste });
        prop_assert!(pasted.is_ok(), "{pasted:?}");
        if snapshot(&book) != before {
            book.undo().unwrap();
            prop_assert_eq!(snapshot(&book), before);
        }
    }
}

fn cell_at(row: u32, col: u16) -> CellPos {
    CellPos::new(
        RowIdx::clamped(i64::from(row)),
        ColIdx::clamped(i64::from(col)),
    )
}

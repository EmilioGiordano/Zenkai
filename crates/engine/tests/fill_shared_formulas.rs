#![allow(clippy::unwrap_used)]

use zenkai_engine::{Engine, EngineError, FillMode, Workbook};
use zenkai_types::{CellPos, ColIdx, Range, RowIdx, SheetId};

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

fn book_with_source_row() -> Workbook {
    let mut book = Workbook::new_empty().unwrap();
    book.set_inputs(
        SHEET,
        pos(0, 0),
        &rows(&[&["5", "=A1*2", "note", "=SUM(A$1:B1)", "Item 1"]]),
    )
    .unwrap();
    book
}

fn row_inputs(book: &Workbook, row: i64) -> Vec<String> {
    (0..5).map(|col| book.input(SHEET, pos(row, col))).collect()
}

#[test]
fn fill_down_mixes_shared_formulas_and_text_in_one_undo_step() {
    let mut book = book_with_source_row();
    book.fill(SHEET, Range::new(pos(0, 0), pos(399, 4)), true)
        .unwrap();
    assert_eq!(
        row_inputs(&book, 399),
        ["5", "=A400*2", "note", "=SUM(A$1:B400)", "Item 1"]
    );
    assert_eq!(book.cell(SHEET, pos(399, 1)).text, "10");
    assert_eq!(book.cell(SHEET, pos(399, 3)).text, "6000");
    book.undo().unwrap();
    assert_eq!(row_inputs(&book, 1), ["", "", "", "", ""]);
    assert_eq!(
        row_inputs(&book, 0),
        ["5", "=A1*2", "note", "=SUM(A$1:B1)", "Item 1"]
    );
    book.redo().unwrap();
    assert_eq!(
        row_inputs(&book, 399),
        ["5", "=A400*2", "note", "=SUM(A$1:B400)", "Item 1"]
    );
    assert_eq!(book.cell(SHEET, pos(399, 1)).text, "10");
}

#[test]
fn fill_right_shares_a_formula_along_a_row() {
    let mut book = Workbook::new_empty().unwrap();
    book.set_inputs(
        SHEET,
        pos(0, 0),
        &rows(&[&["1", "=A1+1"], &["10", "=A2+1"]]),
    )
    .unwrap();
    book.fill(SHEET, Range::new(pos(0, 1), pos(1, 6)), false)
        .unwrap();
    assert_eq!(book.input(SHEET, pos(0, 6)), "=F1+1");
    assert_eq!(book.input(SHEET, pos(1, 6)), "=F2+1");
    assert_eq!(book.cell(SHEET, pos(1, 6)).text, "16");
    book.undo().unwrap();
    assert_eq!(book.input(SHEET, pos(0, 2)), "");
    assert_eq!(book.input(SHEET, pos(1, 6)), "");
}

#[test]
fn fill_down_past_the_last_row_makes_the_cell_an_error_like_excel() {
    let mut book = Workbook::new_empty().unwrap();
    let last = 1_048_575;
    book.set_input(SHEET, pos(last - 2, 0), "=A1048575")
        .unwrap();
    book.fill(SHEET, Range::new(pos(last - 2, 0), pos(last, 0)), true)
        .unwrap();
    assert!(book.input(SHEET, pos(last - 1, 0)).starts_with('='));
    assert!(book.cell(SHEET, pos(last, 0)).text.starts_with('#'));
}

#[test]
fn a_filled_column_is_saved_as_a_shared_formula_and_reopens_equal() {
    let mut book = book_with_source_row();
    book.fill(SHEET, Range::new(pos(0, 0), pos(299, 4)), true)
        .unwrap();
    book.set_input(SHEET, pos(100, 1), "=A101*3").unwrap();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("filled.xlsx");
    let snapshot = book
        .save_snapshot(&path, zenkai_engine::SaveTarget::Document)
        .unwrap();
    zenkai_engine::save_xlsx(snapshot).unwrap();

    let mut archive = zip::ZipArchive::new(std::fs::File::open(&path).unwrap()).unwrap();
    let mut sheet = String::new();
    std::io::Read::read_to_string(
        &mut archive.by_name("xl/worksheets/sheet1.xml").unwrap(),
        &mut sheet,
    )
    .unwrap();
    assert!(
        sheet.contains(r#"t="shared" ref="B1:B100""#),
        "{sheet:.600}"
    );
    assert!(sheet.contains(r#"<f t="shared" si="0"/>"#));
    assert!(sheet.contains("<f>A101*3</f>"));

    for reader in [
        zenkai_engine::XlsxReader::Fast,
        zenkai_engine::XlsxReader::IronCalc,
    ] {
        let reopened = zenkai_engine::open_xlsx_with(&path, reader)
            .unwrap()
            .workbook;
        for row in 0..300 {
            assert_eq!(
                row_inputs(&reopened, row),
                row_inputs(&book, row),
                "row {row}"
            );
            for col in 0..5 {
                assert_eq!(
                    reopened.cell(SHEET, pos(row, col)).text,
                    book.cell(SHEET, pos(row, col)).text,
                    "cell {row},{col}"
                );
            }
        }
    }
}

// As long as Excel allows. Each reference to Y1 or A8 grows by one character two cells on.
fn longest_formula(references: &str) -> String {
    let frame = "=\"\"".len() + references.len();
    format!("=\"{}\"{references}", "x".repeat(8_192 - frame))
}

type Fill = fn(&mut Workbook, Range) -> Result<(), EngineError>;

// Each way to fill, with a reference that grows that way and the steps to the next cell.
const FILLS: [(&str, Fill, &str, (i64, i64)); 4] = [
    (
        "Ctrl+R",
        |book, target| book.fill(SHEET, target, false),
        "&Y1",
        (0, 1),
    ),
    (
        "Ctrl+D",
        |book, target| book.fill(SHEET, target, true),
        "&A8",
        (1, 0),
    ),
    ("handle right", drag_from_first_cell, "&Y1", (0, 1)),
    ("handle down", drag_from_first_cell, "&A8", (1, 0)),
];

fn drag_from_first_cell(book: &mut Workbook, target: Range) -> Result<(), EngineError> {
    let source = Range::single(target.start);
    book.extend(SHEET, source, target, FillMode::Auto)
}

fn first_cell_and((down, across): (i64, i64), copies: i64) -> Range {
    Range::new(pos(0, 0), pos(down * copies, across * copies))
}

#[test]
fn a_fill_whose_last_copy_passes_the_formula_limit_is_refused_and_changes_nothing() {
    for (way, fill, reference, step) in FILLS {
        let source = longest_formula(reference);
        let mut book = Workbook::new_empty().unwrap();
        book.set_input(SHEET, pos(0, 0), &source).unwrap();
        let depth = book.undo_depth();

        let too_far = first_cell_and(step, 2);
        assert!(fill(&mut book, too_far).is_err(), "{way}");
        let held: Vec<String> = too_far
            .positions()
            .map(|cell| book.input(SHEET, cell))
            .collect();
        assert_eq!(held, [source.as_str(), "", ""], "{way}");
        assert_eq!(book.undo_depth(), depth, "{way}");

        let fits = first_cell_and(step, 1);
        fill(&mut book, fits).unwrap();
        assert_eq!(book.input(SHEET, fits.end).len(), 8_192, "{way}");
        book.undo().unwrap();
        assert_eq!(book.input(SHEET, fits.end), "", "{way}");
    }
}

#[test]
fn a_block_whose_last_copy_passes_the_formula_limit_is_refused_and_changes_nothing() {
    let longest = longest_formula("&B8");
    let mut book = Workbook::new_empty().unwrap();
    book.set_inputs(SHEET, pos(0, 0), &rows(&[&["=B1"], &[longest.as_str()]]))
        .unwrap();
    let depth = book.undo_depth();
    let drag_to = |book: &mut Workbook, last: i64| {
        let source = Range::new(pos(0, 0), pos(1, 0));
        let target = Range::new(pos(0, 0), pos(last, 0));
        book.extend(SHEET, source, target, FillMode::Auto)
    };
    assert!(drag_to(&mut book, 3).is_err());
    for row in [2, 3] {
        assert_eq!(book.input(SHEET, pos(row, 0)), "");
    }
    assert_eq!(book.undo_depth(), depth);
    drag_to(&mut book, 2).unwrap();
    assert_eq!(book.input(SHEET, pos(2, 0)), "=B3");
}

#[test]
fn a_refused_line_leaves_the_other_lines_of_the_fill_unwritten() {
    for reference in ["&Y2", "&SUM(XFD2,Y2)"] {
        let source = longest_formula(reference);
        let mut book = Workbook::new_empty().unwrap();
        book.set_inputs(SHEET, pos(0, 0), &rows(&[&["=Y1"], &[source.as_str()]]))
            .unwrap();
        let depth = book.undo_depth();
        let refused = book.fill(SHEET, Range::new(pos(0, 0), pos(1, 2)), false);
        assert!(refused.is_err(), "{reference}");
        assert_eq!(book.input(SHEET, pos(0, 1)), "", "{reference}");
        assert_eq!(book.input(SHEET, pos(1, 1)), "", "{reference}");
        assert_eq!(book.undo_depth(), depth, "{reference}");
    }
}

#[test]
fn a_workbook_saved_after_filling_a_formula_at_the_limit_opens_again() {
    let dir = tempfile::tempdir().unwrap();
    for (index, (way, fill, reference, step)) in FILLS.into_iter().enumerate() {
        let source = longest_formula(&reference.repeat(2));
        let mut book = Workbook::new_empty().unwrap();
        book.set_input(SHEET, pos(0, 0), &source).unwrap();
        let fits = first_cell_and(step, 1);
        fill(&mut book, fits).unwrap();
        let copy = book.input(SHEET, fits.end);
        assert_eq!(copy.len(), 8_192, "{way}");
        let _refused = fill(&mut book, first_cell_and(step, 2));

        let path = dir.path().join(format!("filled{index}.xlsx"));
        let snapshot = book
            .save_snapshot(&path, zenkai_engine::SaveTarget::Document)
            .unwrap();
        zenkai_engine::save_xlsx(snapshot).unwrap();
        let reopened =
            zenkai_engine::open_xlsx(&path).unwrap_or_else(|error| panic!("{way}: {error}"));
        assert_eq!(reopened.workbook.input(SHEET, pos(0, 0)), source, "{way}");
        assert_eq!(reopened.workbook.input(SHEET, fits.end), copy, "{way}");
    }
}

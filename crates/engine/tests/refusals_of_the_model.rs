// Spec: a refusal a user can meet has a variant of its own, which the app shows in its language.
// IronCalc tells it in words, so each is met here through the edit that causes it.
#![allow(clippy::unwrap_used)]

use rust_xlsxwriter::{Format, Workbook as Source, Worksheet};
use zenkai_engine::{Engine, EngineError, FormulaTooBig, Workbook, open_xlsx};
use zenkai_types::{CellPos, ColIdx, Range, RowIdx, SheetId};

const SHEET: SheetId = SheetId(0);

fn pos(a1: &str) -> CellPos {
    CellPos::parse_a1(a1).unwrap()
}

fn range(a1: &str) -> Range {
    Range::parse_a1(a1).unwrap()
}

fn row(index: u32) -> RowIdx {
    RowIdx::new(index).unwrap()
}

fn opened(write: impl FnOnce(&mut Worksheet)) -> Workbook {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("book.xlsx");
    let mut source = Source::new();
    write(source.add_worksheet());
    source.save(&path).unwrap();
    open_xlsx(&path).unwrap().workbook
}

#[test]
fn every_edit_of_part_of_an_array_is_the_same_refusal() {
    let mut book = opened(|sheet| {
        sheet.write_number(4, 0, 5.0).unwrap();
        sheet
            .write_array_formula(0, 2, 2, 2, "{=ROW(A1:A3)}")
            .unwrap();
        sheet
            .write_array_formula(7, 4, 7, 6, "{=COLUMN(A1:C1)}")
            .unwrap();
    });
    type Edit = fn(&mut Workbook) -> Result<(), EngineError>;
    let edits: [(&str, Edit); 11] = [
        ("type", |book| book.set_input(SHEET, pos("C2"), "1")),
        ("type a block", |book| {
            book.set_inputs(SHEET, pos("B2"), &[vec!["1".into(), "2".into()]])
        }),
        ("fill", |book| {
            book.fill_with(SHEET, pos("B2"), "1", range("B2:C2"))
        }),
        ("fill down", |book| book.fill(SHEET, range("C2:C5"), true)),
        ("clear", |book| book.clear(SHEET, range("C2"))),
        ("sort", |book| {
            book.sort(SHEET, range("A2:C5"), ColIdx::default(), false)
        }),
        ("insert rows", |book| book.insert_rows(SHEET, row(1), 1)),
        ("delete rows", |book| book.delete_rows(SHEET, row(1), 1)),
        ("insert columns", |book| {
            book.insert_columns(SHEET, ColIdx::new(5).unwrap(), 1)
        }),
        ("delete columns", |book| {
            book.delete_columns(SHEET, ColIdx::new(5).unwrap(), 1)
        }),
        ("paste", |book| {
            let copied = book.copy(SHEET, range("A5"))?;
            book.paste(SHEET, pos("C2"), &copied, false)
        }),
    ];
    for (name, edit) in edits {
        let refused = edit(&mut book);
        assert!(
            matches!(refused, Err(EngineError::ArrayCellsKept)),
            "{name}: {refused:?}"
        );
        assert_eq!(book.undo_depth(), 0, "{name}");
    }
    assert!(matches!(
        book.typed_refusal(SHEET, pos("C2"), "1"),
        Some(EngineError::ArrayCellsKept)
    ));
}

#[test]
fn a_sort_of_merged_cells_says_which() {
    let mut book = opened(|sheet| {
        let plain = Format::new();
        sheet.merge_range(1, 0, 2, 0, "merged", &plain).unwrap();
        sheet.write_number(3, 0, 1.0).unwrap();
    });
    let refused = book.sort(SHEET, range("A1:B5"), ColIdx::default(), false);
    assert!(
        matches!(refused, Err(EngineError::MergedCells(merge)) if merge == range("A2:A3")),
        "{refused:?}"
    );
}

#[test]
fn an_insert_past_the_end_or_with_too_many_formats_says_which() {
    let mut full = opened(|sheet| {
        sheet.write_number(1_048_575, 0, 1.0).unwrap();
        sheet.write_number(0, 16_383, 1.0).unwrap();
    });
    let refused = [
        full.insert_rows(SHEET, row(0), 1),
        full.insert_columns(SHEET, ColIdx::default(), 1),
    ];
    for refused in refused {
        assert!(
            matches!(refused, Err(EngineError::CellsPastEnd)),
            "{refused:?}"
        );
    }

    let mut formatted = opened(|sheet| {
        let bold = Format::new().set_bold();
        for column in 0..16_384 {
            sheet.write_blank(0, column, &bold).unwrap();
        }
    });
    let refused = formatted.insert_rows(SHEET, row(1), 1_025);
    assert!(
        matches!(refused, Err(EngineError::InsertCopiesTooMuch)),
        "{refused:?}"
    );
    assert_eq!(formatted.undo_depth(), 0);
}

#[test]
fn a_name_no_sheet_can_have_and_a_taken_one_say_which() {
    let mut book = Workbook::new_empty().unwrap();
    book.add_sheet().unwrap();
    let long = "x".repeat(32);
    for name in ["a/b", "", "is part of an array formula:", &long] {
        let refused = book.rename_sheet(SHEET, name);
        assert!(
            matches!(refused, Err(EngineError::BadSheetName)),
            "{name}: {refused:?}"
        );
    }
    let refused = book.rename_sheet(SHEET, "SHEET2");
    assert!(
        matches!(refused, Err(EngineError::SheetNameTaken)),
        "{refused:?}"
    );
}

#[test]
fn a_formula_too_long_or_too_deep_says_which() {
    let mut book = Workbook::new_empty().unwrap();
    let long = format!("=1{}", "+1".repeat(5_000));
    let deep = format!("={}1{}", "(".repeat(300), ")".repeat(300));
    assert!(matches!(
        book.set_input(SHEET, pos("A1"), &long),
        Err(EngineError::FormulaTooBig(FormulaTooBig::Long(10_002)))
    ));
    assert!(matches!(
        book.set_input(SHEET, pos("A1"), &deep),
        Err(EngineError::FormulaTooBig(FormulaTooBig::Deep(300)))
    ));
}

// Spec: whatever sheets are deleted, renamed, added and copied, no formula or name is left
// reading a deleted one, each undo and redo gives back exactly the workbook of that step, and
// the saved file reads the same through both readers.
#![allow(clippy::unwrap_used)]

use std::path::Path;

use proptest::prelude::*;
use rust_xlsxwriter::Workbook as Source;
use zenkai_engine::{
    Engine, EngineError, SaveTarget, Workbook, XlsxReader, open_xlsx, open_xlsx_with, save_xlsx,
};
use zenkai_types::{CellPos, RowIdx, SheetId};

const NAMES: [&str; 5] = ["Sales", "Costs", "New data", "hey!", "Nope"];
const ROWS: usize = 9;

#[derive(Clone, Debug)]
enum Op {
    Formula(usize, usize, String),
    Number(usize, usize, i32),
    InsertRow(usize, u32),
    DeleteRow(usize, u32),
    Add,
    Duplicate(usize),
    Rename(usize, &'static str),
    Delete(usize),
    Undo,
    Redo,
    Save,
}

// Column A holds the numbers and column C the formulas, which only read numbers, so none can
// end up reading itself.
fn formula() -> impl Strategy<Value = String> {
    let sheet = prop::sample::select(vec![
        "Sales!",
        "Costs!",
        "'New data'!",
        "'hey!'!",
        "Nope!",
        "",
    ]);
    let shape = prop::sample::select(vec![
        "=SUM(@A1:A3)",
        "=SUM(@A:A)+Costs!A2",
        "=@$A$5+Sales!$A$5",
        "=@A1",
        "=IFERROR(@A2,\"lost\")",
        "=INDIRECT(\"Sales!A1\")",
        "=one+SUM(two)",
    ]);
    (sheet, shape).prop_map(|(sheet, shape)| shape.replace('@', sheet))
}

fn op() -> impl Strategy<Value = Op> {
    let sheet = 0usize..4;
    let name = prop::sample::select(NAMES.to_vec());
    prop_oneof![
        5 => (sheet.clone(), 1..ROWS, formula()).prop_map(|(s, r, f)| Op::Formula(s, r, f)),
        1 => (sheet.clone(), 1..ROWS, 1i32..9).prop_map(|(s, r, n)| Op::Number(s, r, n)),
        2 => (sheet.clone(), 0u32..4).prop_map(|(s, r)| Op::InsertRow(s, r)),
        1 => (sheet.clone(), 0u32..4).prop_map(|(s, r)| Op::DeleteRow(s, r)),
        1 => Just(Op::Add),
        1 => sheet.clone().prop_map(Op::Duplicate),
        4 => (sheet.clone(), name).prop_map(|(s, n)| Op::Rename(s, n)),
        4 => sheet.prop_map(Op::Delete),
        5 => Just(Op::Undo),
        3 => Just(Op::Redo),
        1 => Just(Op::Save),
    ]
}

fn source(path: &Path) {
    let mut source = Source::new();
    for (name, scale) in [("Reader", 1000), ("Costs", 100), ("Sales", 1)] {
        let sheet = source.add_worksheet().set_name(name).unwrap();
        for row in 0..6 {
            sheet.write_number(row, 0, scale * (row + 1)).unwrap();
        }
    }
    source.define_name("one", "=Sales!$A$1").unwrap();
    source.define_name("two", "=Costs!$A$1:$A$2").unwrap();
    source
        .define_name("list", "=Sales!$A$1,Costs!$A$1")
        .unwrap();
    source.save(path).unwrap();
}

fn cell(column: &str, row: usize) -> CellPos {
    CellPos::parse_a1(&format!("{column}{row}")).unwrap()
}

fn formulas(book: &Workbook) -> Vec<String> {
    let mut formulas: Vec<String> = Vec::new();
    for sheet in book.sheets() {
        formulas.extend((1..=ROWS + 6).map(|row| book.input(sheet.id, cell("C", row))));
    }
    let names = book.defined_names().into_iter();
    formulas.extend(names.map(|name| name.refers_to));
    formulas
}

fn shown(book: &Workbook) -> Vec<String> {
    let mut shown = formulas(book);
    for sheet in book.sheets() {
        shown.push(sheet.name.clone());
        for row in 1..=ROWS + 6 {
            for column in ["A", "C"] {
                shown.push(book.cell(sheet.id, cell(column, row)).text);
            }
        }
    }
    shown
}

fn sheet_at(book: &Workbook, index: usize) -> SheetId {
    let sheets = book.sheets();
    sheets[index % sheets.len()].id
}

fn edit(book: &mut Workbook, op: &Op) -> Result<(), EngineError> {
    match op {
        Op::Formula(sheet, row, formula) => {
            book.set_input(sheet_at(book, *sheet), cell("C", *row), formula)
        }
        Op::Number(sheet, row, number) => {
            book.set_input(sheet_at(book, *sheet), cell("A", *row), &number.to_string())
        }
        Op::InsertRow(sheet, row) => {
            book.insert_rows(sheet_at(book, *sheet), RowIdx::new(*row).unwrap(), 1)
        }
        Op::DeleteRow(sheet, row) => {
            book.delete_rows(sheet_at(book, *sheet), RowIdx::new(*row).unwrap(), 1)
        }
        Op::Add => book.add_sheet().map(|_| ()),
        Op::Duplicate(sheet) => book.duplicate_sheet(sheet_at(book, *sheet)),
        Op::Rename(sheet, name) => book.rename_sheet(sheet_at(book, *sheet), name),
        Op::Delete(sheet) => book.delete_sheet(sheet_at(book, *sheet)),
        Op::Undo | Op::Redo | Op::Save => unreachable!("not an edit"),
    }
}

fn assert_file_agrees(
    book: &Workbook,
    path: &Path,
    target: SaveTarget,
) -> Result<(), TestCaseError> {
    save_xlsx(book.save_snapshot(path, target).unwrap()).unwrap();
    for reader in [XlsxReader::Fast, XlsxReader::IronCalc] {
        let saved = open_xlsx_with(path, reader).unwrap().workbook;
        prop_assert_eq!(shown(&saved), shown(book), "{:?} {:?}", reader, target);
    }
    Ok(())
}

fn every_step_comes_back(ops: &[Op]) -> Result<(), TestCaseError> {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("book.xlsx");
    source(&path);
    let mut book = open_xlsx(&path).unwrap().workbook;
    // What the workbook showed after each step of its history.
    let mut steps = vec![shown(&book)];
    for op in ops {
        let depth = book.undo_depth();
        match op {
            Op::Undo => book.undo().unwrap(),
            Op::Redo => book.redo().unwrap(),
            Op::Save => assert_file_agrees(&book, &path, SaveTarget::Document)?,
            _ => {
                let gone = match op {
                    Op::Delete(sheet) => {
                        let id = sheet_at(&book, *sheet);
                        let sheets = book.sheets();
                        sheets.into_iter().find(|sheet| sheet.id == id)
                    }
                    _ => None,
                };
                let edited = edit(&mut book, op);
                if let (Ok(()), Some(gone)) = (&edited, gone) {
                    for formula in formulas(&book) {
                        let reads = [format!("{}!", gone.name), format!("{}'!", gone.name)]
                            .iter()
                            .any(|sheet| formula.contains(sheet));
                        prop_assert!(!reads || formula.contains("INDIRECT"), "{formula}");
                    }
                }
                if book.undo_depth() > depth {
                    prop_assert_eq!(book.undo_depth(), depth + 1);
                    steps.truncate(depth + 1);
                    steps.push(shown(&book));
                }
            }
        }
        prop_assert_eq!(&shown(&book), &steps[book.undo_depth()], "after {:?}", op);
    }
    assert_file_agrees(&book, &dir.path().join("copy.xlsx"), SaveTarget::Copy)?;
    while book.undo_depth() > 0 {
        book.undo().unwrap();
        prop_assert_eq!(&shown(&book), &steps[book.undo_depth()], "undoing");
    }
    for step in &steps[1..] {
        book.redo().unwrap();
        prop_assert_eq!(&shown(&book), step, "redoing");
    }
    Ok(())
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(96))]

    #[test]
    fn sheets_come_and_go_and_every_step_comes_back(ops in prop::collection::vec(op(), 1..24)) {
        every_step_comes_back(&ops)?;
    }
}

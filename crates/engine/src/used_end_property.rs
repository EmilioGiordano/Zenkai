// The cached used end of every sheet equals a fresh walk of the sheet after any edit,
// undo or redo, including spills that grow or shrink on another sheet and steps that
// move or remove sheets. A copy, which is cut at that end, matches one that walks.
#![allow(clippy::unwrap_used)]

use std::io::{Cursor, Read, Write};

use proptest::prelude::*;
use zenkai_types::{CellPos, ColIdx, Range, RowIdx, SheetId, StyleChange};

use crate::fill::FillMode;
use crate::workbook::{Engine, Workbook, select};

const ROWS: i64 = 8;
const COLS: i64 = 6;

#[derive(Clone, Debug)]
enum Op {
    Set(u32, i64, i64, String),
    Block(u32, i64, i64, Vec<Vec<String>>),
    Clear(u32, i64, i64, i64, i64),
    ClearAll(u32, i64, i64, i64, i64),
    Bold(u32, i64, i64, i64, i64),
    NumberFormat(u32, i64, i64, i64, i64),
    BoldColumn(u32, i64),
    RowHeight(u32, i64),
    Freeze(u32, i64),
    InsertRow(u32, i64),
    DeleteRow(u32, i64),
    HideRow(u32, i64),
    Fill(u32, i64, i64, i64, i64, bool),
    Extend(u32, i64, i64, i64),
    Paste(u32, i64, i64, u32, i64, i64, bool),
    DeleteSheet(u32),
    MoveSheet(u32, u32),
    Undo,
    Redo,
    UndoProfiled,
    RedoProfiled,
}

fn pos(row: i64, col: i64) -> CellPos {
    CellPos::new(RowIdx::clamped(row), ColIdx::clamped(col))
}

fn value() -> impl Strategy<Value = String> {
    prop_oneof![
        Just(String::new()),
        (-5i32..5).prop_map(|n| n.to_string()),
        Just("=A1+1".to_string()),
        (1i32..4).prop_map(|n| format!("=SEQUENCE({n})")),
        Just("=IF(Sheet2!A1>0,SEQUENCE(3),1)".to_string()),
        Just("=IF(B1>0,SEQUENCE(4),0)".to_string()),
        Just("=SEQUENCE(MAX(1,Sheet1!A1))".to_string()),
    ]
}

fn op() -> impl Strategy<Value = Op> {
    let sheet = 0u32..2;
    let row = 0..ROWS;
    let col = 0..COLS;
    let area = (row.clone(), col.clone(), row.clone(), col.clone());
    prop_oneof![
        4 => (sheet.clone(), row.clone(), col.clone(), value())
            .prop_map(|(s, r, c, v)| Op::Set(s, r, c, v)),
        1 => (
            sheet.clone(),
            row.clone(),
            col.clone(),
            prop::collection::vec(prop::collection::vec(value(), 1..3), 1..3)
        )
            .prop_map(|(s, r, c, rows)| Op::Block(s, r, c, rows)),
        1 => (sheet.clone(), area.clone()).prop_map(|(s, (a, b, c, d))| Op::Clear(s, a, b, c, d)),
        1 => (sheet.clone(), area.clone()).prop_map(|(s, (a, b, c, d))| Op::ClearAll(s, a, b, c, d)),
        1 => (sheet.clone(), area.clone()).prop_map(|(s, (a, b, c, d))| Op::Bold(s, a, b, c, d)),
        1 => (sheet.clone(), area).prop_map(|(s, (a, b, c, d))| Op::NumberFormat(s, a, b, c, d)),
        1 => (sheet.clone(), col.clone()).prop_map(|(s, c)| Op::BoldColumn(s, c)),
        1 => (sheet.clone(), row.clone()).prop_map(|(s, r)| Op::RowHeight(s, r)),
        1 => (sheet.clone(), row.clone()).prop_map(|(s, r)| Op::Freeze(s, r)),
        1 => (sheet.clone(), row.clone()).prop_map(|(s, r)| Op::InsertRow(s, r)),
        1 => (sheet.clone(), row.clone()).prop_map(|(s, r)| Op::DeleteRow(s, r)),
        1 => (sheet.clone(), row).prop_map(|(s, r)| Op::HideRow(s, r)),
        2 => (sheet.clone(), 0..ROWS + 3, 0..COLS + 2, 0..ROWS + 3, 0..COLS + 2, any::<bool>())
            .prop_map(|(s, a, b, c, d, down)| Op::Fill(s, a, b, c, d, down)),
        1 => (sheet.clone(), 0..ROWS, 0..COLS, 1..5i64)
            .prop_map(|(s, r, c, more)| Op::Extend(s, r, c, more)),
        2 => (sheet.clone(), 0..ROWS, 0..COLS, sheet.clone(), 0..ROWS + 3, 0..COLS + 2, any::<bool>())
            .prop_map(|(s, r, c, to, a, b, cut)| Op::Paste(s, r, c, to, a, b, cut)),
        1 => sheet.clone().prop_map(Op::DeleteSheet),
        1 => (sheet.clone(), sheet).prop_map(|(s, to)| Op::MoveSheet(s, to)),
        3 => Just(Op::Undo),
        2 => Just(Op::Redo),
        1 => Just(Op::UndoProfiled),
        1 => Just(Op::RedoProfiled),
    ]
}

fn block() -> impl Strategy<Value = Range> {
    (0..ROWS + 3, 0..COLS + 2, 0..4i64, 0..4i64).prop_map(|(row, col, height, width)| {
        Range::new(pos(row, col), pos(row + height, col + width))
    })
}

// Two sheets, the first holding a dynamic array of BDH, a function IronCalc lacks, cached
// over C3:D6 as Excel saves it with the add-in: no evaluation spills it again.
fn two_sheets() -> Workbook {
    let mut book = Workbook::new_empty().unwrap();
    book.add_sheet().unwrap();
    let rows: String = (3..=6)
        .map(|row| {
            let first = if row == 3 {
                r#"<c r="C3" cm="1"><f t="array" ref="C3:D6">BDH(A1)</f><v>3</v></c>"#.to_string()
            } else {
                format!(r#"<c r="C{row}"><v>{row}</v></c>"#)
            };
            format!(
                r#"<row r="{row}">{first}<c r="D{row}"><v>{}</v></c></row>"#,
                row * 10
            )
        })
        .collect();
    let mut archive = zip::ZipArchive::new(Cursor::new(book.to_xlsx().unwrap())).unwrap();
    let mut out = Cursor::new(Vec::new());
    {
        let mut writer = zip::ZipWriter::new(&mut out);
        for index in 0..archive.len() {
            let mut file = archive.by_index(index).unwrap();
            let name = file.name().to_string();
            let mut bytes = Vec::new();
            file.read_to_end(&mut bytes).unwrap();
            if name == "xl/worksheets/sheet1.xml" {
                let xml = String::from_utf8(bytes).unwrap();
                let empty = "<sheetData></sheetData>";
                assert!(xml.contains(empty), "{xml}");
                bytes = xml
                    .replacen(empty, &format!("<sheetData>{rows}</sheetData>"), 1)
                    .into_bytes();
            }
            writer
                .start_file(name, zip::write::FileOptions::default())
                .unwrap();
            writer.write_all(&bytes).unwrap();
        }
        writer.finish().unwrap();
    }
    // Undo must not take the second sheet away again.
    let book = Workbook::from_xlsx_bytes(&out.into_inner(), "two sheets").unwrap();
    assert_eq!(book.input(SheetId(0), pos(2, 2)), "=BDH(A1)");
    assert_eq!(book.cell(SheetId(0), pos(5, 3)).text, "60");
    book
}

fn walked_copy(book: &mut Workbook, sheet: SheetId, block: Range) -> serde_json::Value {
    book.model.select_without_invalidation(|model| {
        select(model, sheet, block).unwrap();
        serde_json::to_value(model.copy_to_clipboard().unwrap()).unwrap()
    })
}

fn assert_copies_match_walked(book: &mut Workbook, sheet: SheetId, block: Range) {
    let walked = walked_copy(book, sheet, block);
    let copied = book.copy(sheet, block).unwrap();
    assert_eq!(copied.payload, walked, "{block:?} on sheet {}", sheet.0);
    assert_eq!(Some(copied.text.as_str()), walked["csv"].as_str());
}

fn apply(book: &mut Workbook, op: &Op) {
    let span = |a, b, c, d| Range::new(pos(a, b), pos(c, d));
    // Refused edits are fine here: only the used end afterwards is under test.
    let _refused = match op {
        Op::Set(s, r, c, v) => book.set_input(SheetId(*s), pos(*r, *c), v),
        Op::Block(s, r, c, rows) => book.set_inputs(SheetId(*s), pos(*r, *c), rows),
        Op::Clear(s, a, b, c, d) => book.clear(SheetId(*s), span(*a, *b, *c, *d)),
        Op::ClearAll(s, a, b, c, d) => book.clear_all(SheetId(*s), span(*a, *b, *c, *d)),
        Op::Bold(s, a, b, c, d) => {
            book.apply_style(SheetId(*s), span(*a, *b, *c, *d), StyleChange::Bold(true))
        }
        Op::NumberFormat(s, a, b, c, d) => {
            book.set_number_format(SheetId(*s), span(*a, *b, *c, *d), "0.00")
        }
        Op::BoldColumn(s, c) => book.apply_style(
            SheetId(*s),
            Range::new(pos(0, *c), pos(i64::from(zenkai_types::MAX_ROWS) - 1, *c)),
            StyleChange::Bold(true),
        ),
        Op::RowHeight(s, r) => book.set_row_height(SheetId(*s), RowIdx::clamped(*r), 40.0),
        Op::Freeze(s, r) => book.set_frozen(SheetId(*s), u32::try_from(*r).unwrap(), 1),
        Op::InsertRow(s, r) => book.insert_rows(SheetId(*s), RowIdx::clamped(*r), 1),
        Op::DeleteRow(s, r) => book.delete_rows(SheetId(*s), RowIdx::clamped(*r), 1),
        Op::HideRow(s, r) => book.set_rows_hidden(SheetId(*s), span(*r, 0, *r, 0), true),
        Op::Fill(s, a, b, c, d, down) => book.fill(SheetId(*s), span(*a, *b, *c, *d), *down),
        Op::Extend(s, r, c, more) => book.extend(
            SheetId(*s),
            span(*r, *c, *r, *c),
            span(*r, *c, *r + *more, *c),
            FillMode::Auto,
        ),
        Op::Paste(s, r, c, to, a, b, cut) => book
            .copy(SheetId(*s), span(*r, *c, *r + 2, *c + 1))
            .and_then(|copied| book.paste(SheetId(*to), pos(*a, *b), &copied, *cut)),
        Op::DeleteSheet(s) => book.delete_sheet(SheetId(*s)),
        Op::MoveSheet(s, to) => book.move_sheet(SheetId(*s), *to),
        Op::Undo => book.undo(),
        Op::Redo => book.redo(),
        Op::UndoProfiled => book.undo_profiled().map(|_| ()),
        Op::RedoProfiled => book.redo_profiled().map(|_| ()),
    };
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 128, ..ProptestConfig::default() })]

    #[test]
    fn cached_end_matches_a_fresh_walk(ops in prop::collection::vec(op(), 1..24)) {
        let mut book = two_sheets();
        for op in &ops {
            apply(&mut book, op);
            book.warm_used_areas();
            for sheet in book.sheets() {
                prop_assert_eq!(
                    Some(book.used_end(sheet.id)),
                    book.walked_end(sheet.id),
                    "after {:?} on sheet {}", op, sheet.id.0
                );
            }
        }
    }

    #[test]
    fn copying_any_block_matches_a_copy_that_walks_the_sheet(
        ops in prop::collection::vec(op(), 1..24),
        blocks in prop::collection::vec(block(), 1..4),
    ) {
        let mut book = two_sheets();
        // The copies after each op leave every end cached, so the next op must keep it right.
        for op in &ops {
            apply(&mut book, op);
            for sheet in book.sheets() {
                for block in &blocks {
                    assert_copies_match_walked(&mut book, sheet.id, *block);
                }
            }
        }
    }
}

#[test]
fn a_spill_shrunk_while_evaluating_reaches_the_cached_end() {
    let mut book = Workbook::new_empty().unwrap();
    book.add_sheet().unwrap();
    book = Workbook::from_xlsx_bytes(&book.to_xlsx().unwrap(), "two sheets").unwrap();
    let text = |cells: &[&str]| cells.iter().map(|cell| cell.to_string()).collect();
    let ops = [
        Op::Block(
            1,
            0,
            0,
            vec![
                text(&["=IF(B1>0,SEQUENCE(4),0)", "=SEQUENCE(MAX(1,Sheet1!A1))"]),
                text(&["0"]),
            ],
        ),
        Op::Bold(0, 0, 0, 0, 0),
        Op::Block(0, 0, 1, vec![text(&["=IF(Sheet2!A1>0,SEQUENCE(3),1)"])]),
    ];
    for op in &ops {
        apply(&mut book, op);
        book.warm_used_areas();
    }
    assert_eq!(book.used_end(SheetId(0)), pos(0, 1));
    assert_eq!(Some(book.used_end(SheetId(0))), book.walked_end(SheetId(0)));
}

// Replacing or clearing the anchor of a cached array removes its spill, and no full
// evaluation follows: nothing computes the array again.
#[test]
fn replacing_or_clearing_a_cached_array_anchor_moves_the_cached_end() {
    let sheet = SheetId(0);
    let whole = Range::new(pos(0, 0), pos(ROWS - 1, COLS - 1));
    let edits: [fn(&mut Workbook); 2] = [
        |book| book.set_input(SheetId(0), pos(2, 2), "5").unwrap(),
        |book| book.clear(SheetId(0), Range::single(pos(2, 2))).unwrap(),
    ];
    for edit in edits {
        let mut book = two_sheets();
        book.warm_used_areas();
        assert_eq!(book.used_end(sheet), pos(5, 3));
        edit(&mut book);
        assert_eq!(book.cell(sheet, pos(5, 3)).text, "");
        assert_eq!(Some(book.used_end(sheet)), book.walked_end(sheet));
        assert_eq!(book.used_end(sheet).col, ColIdx::clamped(2));
        assert_copies_match_walked(&mut book, sheet, whole);
    }
}

// A1:D20 under a filter that shows three runs of rows, the header in the first, each run
// copied on its own as Select Visible Cells and Ctrl+C do.
#[test]
fn copying_each_visible_block_matches_a_copy_that_walks_the_sheet() {
    let sheet = SheetId(0);
    let mut book = Workbook::new_empty().unwrap();
    let header: Vec<String> = ["Item", "Qty", "Price", "Total"].map(String::from).to_vec();
    book.set_inputs(sheet, pos(0, 0), &[header]).unwrap();
    let rows: Vec<Vec<String>> = (2..=20)
        .map(|row| {
            vec![
                format!("item {row}"),
                (row % 7).to_string(),
                format!("{}.5", row * 3),
                format!("=B{row}*C{row}"),
            ]
        })
        .collect();
    book.set_inputs(sheet, pos(1, 0), &rows).unwrap();
    book.apply_style(
        sheet,
        Range::new(pos(0, 0), pos(0, 3)),
        StyleChange::Bold(true),
    )
    .unwrap();
    book.set_number_format(sheet, Range::new(pos(1, 3), pos(19, 3)), "#,##0.00")
        .unwrap();
    for (first, last) in [(3, 5), (9, 14)] {
        book.set_rows_hidden(sheet, Range::new(pos(first, 0), pos(last, 0)), true)
            .unwrap();
    }
    let blocks = [
        Range::new(pos(0, 0), pos(2, 3)),
        Range::new(pos(6, 0), pos(8, 3)),
        Range::new(pos(15, 0), pos(19, 3)),
        Range::new(pos(15, 0), pos(40, 6)),
    ];
    for block in blocks {
        assert_copies_match_walked(&mut book, sheet, block);
    }
    book.clear_all(sheet, Range::new(pos(19, 0), pos(19, 3)))
        .unwrap();
    for block in blocks {
        assert_copies_match_walked(&mut book, sheet, block);
    }
}

// The cached end is pinned short of the cells on purpose: a copy that still reached them
// would have walked the sheet, which costs every cell of it on each copied block.
#[test]
fn a_copy_is_cut_at_the_cached_end_without_walking_the_sheet() {
    let sheet = SheetId(0);
    let mut book = Workbook::new_empty().unwrap();
    let rows: Vec<Vec<String>> = (1..=10)
        .map(|row| vec![row.to_string(), format!("b{row}"), format!("c{row}")])
        .collect();
    book.set_inputs(sheet, pos(0, 0), &rows).unwrap();
    book.model.pin_used_end(sheet, pos(2, 1));
    let copied = book.copy(sheet, Range::new(pos(0, 0), pos(9, 2))).unwrap();
    assert_eq!(copied.payload["range"], serde_json::json!([1, 1, 3, 2]));
    let lines: Vec<&str> = copied.text.lines().collect();
    assert_eq!(lines, ["1\tb1", "2\tb2", "3\tb3"]);
}

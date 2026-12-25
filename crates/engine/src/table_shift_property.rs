// Random row and column inserts, deletes, undos and redos around an Excel table must
// keep the saved xl/tables/table1.xml ranges aligned with an independent reference model,
// or fall back to dropping and reporting Unsupported::Tables in the exact fallback cases,
// and leave formulas naming the table reading what a fresh load of the workbook reads.
#![allow(clippy::unwrap_used)]

use std::io::{Cursor, Read, Write};
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};

use proptest::prelude::*;
use zenkai_types::{CellPos, ColIdx, LineAxis, LineChange, LineOp, Range, RowIdx, SheetId};

use crate::file::{Unsupported, open_xlsx};
use crate::save::{SaveTarget, save_xlsx};
use crate::table_xml::{format_table_range, parse_table};
use crate::workbook::{Engine, Workbook};

const MAIN: &str = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";
const REL_NS: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const PKG_RELS: &str = "http://schemas.openxmlformats.org/package/2006/relationships";

#[derive(Clone, Copy, Debug)]
enum Step {
    Move(LineOp),
    // Two moves in one undo step, as an insert or delete over several whole lines makes.
    Joined(LineOp, LineOp),
    Undo,
    Redo,
}

#[derive(Clone, Copy, Debug)]
enum SafeStep {
    InsertRowAbove(u32),
    InsertRowInside { offset: u32, count: u32 },
    InsertRowBelow(u32),
    DeleteRowAbove,
    DeleteRowInside(u32),
    DeleteRowBelow,
    InsertColLeft(u16),
    InsertColRight(u16),
    DeleteColLeft,
    DeleteColRight,
    Undo,
    Redo,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct ModelTable {
    r1: u32,
    r2: u32,
    c1: u32,
    c2: u32,
    data_filled: Vec<bool>,
    columns: Vec<String>,
}

impl ModelTable {
    fn initial() -> ModelTable {
        ModelTable {
            r1: 3,
            r2: 8,
            c1: 2,
            c2: 4,
            data_filled: vec![true; 4],
            columns: ["Item", "Qty", "Amt"].map(String::from).to_vec(),
        }
    }

    fn range(&self) -> Range {
        Range::new(
            CellPos::new(
                RowIdx::new(self.r1).unwrap(),
                ColIdx::new(self.c1 as u16).unwrap(),
            ),
            CellPos::new(
                RowIdx::new(self.r2).unwrap(),
                ColIdx::new(self.c2 as u16).unwrap(),
            ),
        )
    }

    fn filter_range(&self) -> Range {
        Range::new(
            CellPos::new(
                RowIdx::new(self.r1).unwrap(),
                ColIdx::new(self.c1 as u16).unwrap(),
            ),
            CellPos::new(
                RowIdx::new(self.r2 - 1).unwrap(),
                ColIdx::new(self.c2 as u16).unwrap(),
            ),
        )
    }

    fn sort_range(&self) -> Range {
        Range::new(
            CellPos::new(
                RowIdx::new(self.r1 + 1).unwrap(),
                ColIdx::new(self.c1 as u16).unwrap(),
            ),
            CellPos::new(
                RowIdx::new(self.r2 - 1).unwrap(),
                ColIdx::new(self.c2 as u16).unwrap(),
            ),
        )
    }

    fn apply(&self, op: LineOp) -> Option<ModelTable> {
        let mut next = self.clone();
        match (op.axis, op.change) {
            (LineAxis::Row, LineChange::Insert) => {
                if op.at <= self.r1 {
                    next.r1 += op.count;
                    next.r2 += op.count;
                } else if op.at <= self.r2 {
                    let insert_at = (op.at - (self.r1 + 1)) as usize;
                    next.data_filled.splice(
                        insert_at..insert_at,
                        std::iter::repeat_n(false, op.count as usize),
                    );
                    next.r2 += op.count;
                }
                Some(next)
            }
            (LineAxis::Row, LineChange::Delete) => {
                let del_last = op.at + op.count - 1;
                if op.at > self.r2 {
                    Some(next)
                } else if del_last < self.r1 {
                    next.r1 -= op.count;
                    next.r2 -= op.count;
                    Some(next)
                } else {
                    if op.at <= self.r1 && del_last >= self.r1 {
                        return None;
                    }
                    if op.at <= self.r2 && del_last >= self.r2 {
                        return None;
                    }
                    let start = (op.at - (self.r1 + 1)) as usize;
                    let end = start + op.count as usize;
                    if op.count as usize >= next.data_filled.len() {
                        return None;
                    }
                    next.data_filled.drain(start..end);
                    next.r2 -= op.count;
                    Some(next)
                }
            }
            (LineAxis::Column, LineChange::Insert) => {
                if op.at <= self.c1 {
                    next.c1 += op.count;
                    next.c2 += op.count;
                } else if op.at <= self.c2 {
                    let at = (op.at - self.c1) as usize;
                    let free = (1..)
                        .map(|number| format!("Column{number}"))
                        .filter(|name| !self.columns.contains(name))
                        .take(op.count as usize);
                    next.columns.splice(at..at, free);
                    next.c2 += op.count;
                }
                Some(next)
            }
            (LineAxis::Column, LineChange::Delete) => {
                let del_last = op.at + op.count - 1;
                if del_last < self.c1 {
                    next.c1 -= op.count;
                    next.c2 -= op.count;
                } else if op.at <= self.c2 {
                    let left: Vec<_> = (self.c1..)
                        .zip(&self.columns)
                        .filter(|(column, _)| *column < op.at || *column > del_last)
                        .map(|(_, name)| name.clone())
                        .collect();
                    if left.is_empty() {
                        return None;
                    }
                    next.c1 = self.c1.min(op.at);
                    next.c2 = next.c1 + u32::try_from(left.len()).unwrap() - 1;
                    next.columns = left;
                }
                Some(next)
            }
        }
    }
}

fn write_table_book(path: &Path) {
    let mut book = Workbook::new_empty().unwrap();
    let sheet = SheetId(0);
    let rows = vec![
        vec!["Item".to_string(), "Qty".to_string(), "Amt".to_string()],
        vec!["a".to_string(), "1".to_string(), "=D5*2".to_string()],
        vec!["b".to_string(), "2".to_string(), "=D6*2".to_string()],
        vec!["c".to_string(), "3".to_string(), "=D7*2".to_string()],
        vec!["d".to_string(), "4".to_string(), "=D8*2".to_string()],
        vec![
            "Total".to_string(),
            "=SUM(D5:D8)".to_string(),
            "=SUM(E5:E8)".to_string(),
        ],
    ];
    book.set_inputs(sheet, CellPos::parse_a1("C4").unwrap(), &rows)
        .unwrap();
    // Formulas naming the table, typed before it exists so the file read gives them to it.
    let named = vec![
        vec!["=COUNTA(Grid[Item])".to_string()],
        vec!["=SUM(Grid[Qty])".to_string()],
        vec!["=SUM(Grid[[#Totals],[Qty]])".to_string()],
        vec!["=COUNTA(Grid[#All])".to_string()],
        vec!["=COUNTA(Grid[#Data])".to_string()],
        vec!["=SUM(Grid[#Totals])".to_string()],
        vec!["=SUM(Grid[Amt])".to_string()],
    ];
    book.set_inputs(sheet, CellPos::parse_a1("A1").unwrap(), &named)
        .unwrap();
    let table_xml = format!(
        concat!(
            r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#,
            r#"<table xmlns="{MAIN}" id="1" name="Grid" displayName="Grid" ref="C4:E9" headerRowCount="1" totalsRowCount="1">"#,
            r#"<autoFilter ref="C4:E8"><sortState ref="C5:E8"><sortCondition ref="D5:D8"/></sortState></autoFilter>"#,
            r#"<tableColumns count="3">"#,
            r#"<tableColumn id="1" name="Item" totalsRowLabel="Total"/>"#,
            r#"<tableColumn id="2" name="Qty" totalsRowFunction="sum"><totalsRowFormula>SUM(D5:D8)</totalsRowFormula></tableColumn>"#,
            r#"<tableColumn id="3" name="Amt" totalsRowFunction="custom"><calculatedColumnFormula>Grid[[#This Row],[Qty]]*2</calculatedColumnFormula><totalsRowFormula>SUBTOTAL(109,[Amt])</totalsRowFormula></tableColumn>"#,
            r#"</tableColumns><tableStyleInfo name="TableStyleMedium2"/></table>"#
        ),
        MAIN = MAIN,
    );
    let rels_xml = format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><Relationships xmlns="{PKG_RELS}"><Relationship Id="rId1" Type="{REL_NS}/table" Target="../tables/table1.xml"/></Relationships>"#
    );
    let override_xml = r#"<Override PartName="/xl/tables/table1.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.table+xml"/>"#;
    let base = book.to_xlsx().unwrap();
    let mut archive = zip::ZipArchive::new(Cursor::new(base)).unwrap();
    let mut out = Cursor::new(Vec::new());
    {
        let mut writer = zip::ZipWriter::new(&mut out);
        let options =
            zip::write::FileOptions::default().compression_method(zip::CompressionMethod::Deflated);
        for index in 0..archive.len() {
            let mut entry = archive.by_index(index).unwrap();
            let name = entry.name().to_string();
            let mut body = Vec::new();
            entry.read_to_end(&mut body).unwrap();
            if name == "[Content_Types].xml" {
                let text = String::from_utf8(body).unwrap();
                body = text
                    .replacen("</Types>", &format!("{override_xml}</Types>"), 1)
                    .into_bytes();
            } else if name == "xl/worksheets/sheet1.xml" {
                let text = String::from_utf8(body).unwrap();
                body = text
                    .replacen(
                        "</worksheet>",
                        r#"<tableParts count="1"><tablePart r:id="rId1"/></tableParts></worksheet>"#,
                        1,
                    )
                    .into_bytes();
            }
            writer.start_file(&name, options).unwrap();
            writer.write_all(&body).unwrap();
        }
        writer
            .start_file("xl/worksheets/_rels/sheet1.xml.rels", options)
            .unwrap();
        writer.write_all(rels_xml.as_bytes()).unwrap();
        writer.start_file("xl/tables/table1.xml", options).unwrap();
        writer.write_all(table_xml.as_bytes()).unwrap();
        writer.finish().unwrap();
    }
    std::fs::write(path, out.into_inner()).unwrap();
}

fn read_part(path: &Path, entry: &str) -> Option<String> {
    let bytes = std::fs::read(path).unwrap();
    let mut archive = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
    let mut file = archive.by_name(entry).ok()?;
    let mut text = String::new();
    file.read_to_string(&mut text).unwrap();
    Some(text)
}

fn run_move(book: &mut Workbook, op: LineOp) {
    let sheet = SheetId(0);
    match (op.axis, op.change) {
        (LineAxis::Row, LineChange::Insert) => book
            .insert_rows(sheet, RowIdx::new(op.at).unwrap(), op.count)
            .unwrap(),
        (LineAxis::Row, LineChange::Delete) => book
            .delete_rows(sheet, RowIdx::new(op.at).unwrap(), op.count)
            .unwrap(),
        (LineAxis::Column, LineChange::Insert) => book
            .insert_columns(sheet, ColIdx::new(op.at as u16).unwrap(), op.count as u16)
            .unwrap(),
        (LineAxis::Column, LineChange::Delete) => book
            .delete_columns(sheet, ColIdx::new(op.at as u16).unwrap(), op.count as u16)
            .unwrap(),
    }
}

fn verify_saved_matches_model(
    book: &Workbook,
    path: &Path,
    target: SaveTarget,
    expected: Option<&ModelTable>,
) -> Result<(), TestCaseError> {
    let sheet = SheetId(0);
    let snap = book.save_snapshot(path, target).unwrap();
    match expected {
        Some(model_table) => {
            prop_assert!(snap.dropped().is_empty(), "dropped {:?}", snap.dropped());
            save_xlsx(snap).unwrap();
            let xml = read_part(path, "xl/tables/table1.xml").unwrap();
            let parsed = parse_table(&xml).unwrap();
            prop_assert_eq!(parsed.range, model_table.range());
            let expected_filter = format!(
                r#"<autoFilter ref="{}">"#,
                format_table_range(model_table.filter_range())
            );
            let expected_sort = format!(
                r#"<sortState ref="{}">"#,
                format_table_range(model_table.sort_range())
            );
            prop_assert!(xml.contains(&expected_filter), "{xml}");
            // The rows were sorted by Qty.
            let has = |name: &str| model_table.columns.iter().any(|column| column == name);
            let sorted = has("Qty");
            prop_assert_eq!(xml.contains(&expected_sort), sorted, "{}", xml);
            prop_assert_eq!(&parsed.columns, &model_table.columns);
            let sheet_xml = read_part(path, "xl/worksheets/sheet1.xml").unwrap();
            prop_assert!(sheet_xml.contains("<tableParts"), "{sheet_xml}");
            let mut reopened = open_xlsx(path).unwrap().workbook;
            let probe = CellPos::new(
                RowIdx::new(0).unwrap(),
                ColIdx::new((model_table.c2 + 2) as u16).unwrap(),
            );
            reopened
                .set_input(sheet, probe, "=COUNTA(Grid[Item])")
                .unwrap();
            let filled = model_table.data_filled.iter().filter(|&&f| f).count() as f64;
            let expected_filled = has("Item").then_some(filled);
            prop_assert_eq!(reopened.cell(sheet, probe).number, expected_filled);
        }
        None => {
            prop_assert!(
                snap.dropped().contains(&Unsupported::Tables),
                "expected Tables dropped, got {:?}",
                snap.dropped()
            );
            save_xlsx(snap).unwrap();
            let sheet_xml = read_part(path, "xl/worksheets/sheet1.xml").unwrap();
            prop_assert!(!sheet_xml.contains("<tableParts"), "{sheet_xml}");
        }
    }
    Ok(())
}

// Every cell as the edits left it against the same workbook loaded again from what it
// stores, which parses each formula afresh against the tables where they are now.
fn verify_cells_read_as_after_a_load(book: &Workbook, dir: &Path) -> Result<(), TestCaseError> {
    let dump = dir.join("book.hib");
    let kept = book.hibernate(&dump).unwrap();
    let loaded = Workbook::wake(&dump, &kept).unwrap();
    let sheet = SheetId(0);
    for row in 0..40 {
        for col in 0..16 {
            let at = CellPos::new(RowIdx::new(row).unwrap(), ColIdx::new(col).unwrap());
            prop_assert_eq!(book.input(sheet, at), loaded.input(sheet, at), "{:?}", at);
            prop_assert_eq!(book.cell(sheet, at), loaded.cell(sheet, at), "{:?}", at);
        }
    }
    Ok(())
}

// Rows inserted into the data body hold the Amt column's calculated formula, as in Excel.
fn verify_rows_take_the_calculated_formula(
    book: &Workbook,
    table: &ModelTable,
    op: LineOp,
) -> Result<(), TestCaseError> {
    let amt = ColIdx::new(u16::try_from(table.c1 + 2).unwrap()).unwrap();
    for row in op.at..op.at + op.count {
        let at = CellPos::new(RowIdx::new(row).unwrap(), amt);
        prop_assert_eq!(
            book.input(SheetId(0), at),
            "=Grid[[#This Row],[Qty]]*2",
            "{:?}",
            at
        );
    }
    Ok(())
}

// While the table survives every edit, the formulas naming it keep their structured text, as
// in Excel: none reads it as a range written out, which is always absolute.
fn verify_formulas_keep_naming_the_table(book: &Workbook) -> Result<(), TestCaseError> {
    let sheet = SheetId(0);
    for row in 0..40 {
        for col in 0..16 {
            let at = CellPos::new(RowIdx::new(row).unwrap(), ColIdx::new(col).unwrap());
            let input = book.input(sheet, at);
            prop_assert!(!input.contains('$'), "{:?} holds {}", at, input);
        }
    }
    Ok(())
}

fn safe_step_strategy() -> impl Strategy<Value = SafeStep> {
    prop_oneof![
        3 => (1u32..3).prop_map(SafeStep::InsertRowAbove),
        3 => (0u32..8, 1u32..3).prop_map(|(offset, count)| SafeStep::InsertRowInside { offset, count }),
        1 => (1u32..3).prop_map(SafeStep::InsertRowBelow),
        2 => Just(SafeStep::DeleteRowAbove),
        3 => (0u32..8).prop_map(SafeStep::DeleteRowInside),
        1 => Just(SafeStep::DeleteRowBelow),
        3 => (1u16..3).prop_map(SafeStep::InsertColLeft),
        1 => (1u16..3).prop_map(SafeStep::InsertColRight),
        2 => Just(SafeStep::DeleteColLeft),
        1 => Just(SafeStep::DeleteColRight),
        2 => Just(SafeStep::Undo),
        1 => Just(SafeStep::Redo),
    ]
}

fn line_op(axis: LineAxis, change: LineChange, at: u32, count: u32) -> LineOp {
    LineOp {
        axis,
        change,
        at,
        count,
    }
}

fn any_move_strategy() -> impl Strategy<Value = LineOp> {
    use LineAxis::{Column, Row};
    use LineChange::{Delete, Insert};
    prop_oneof![
        4 => (0u32..14, 1u32..4).prop_map(|(at, count)| line_op(Row, Insert, at, count)),
        4 => (0u32..14, 1u32..3).prop_map(|(at, count)| line_op(Row, Delete, at, count)),
        3 => (0u32..8, 1u32..3).prop_map(|(at, count)| line_op(Column, Insert, at, count)),
        3 => (0u32..8, 1u32..3).prop_map(|(at, count)| line_op(Column, Delete, at, count)),
    ]
}

fn any_step_strategy() -> impl Strategy<Value = Step> {
    prop_oneof![
        14 => any_move_strategy().prop_map(Step::Move),
        4 => (any_move_strategy(), any_move_strategy())
            .prop_map(|(first, then)| Step::Joined(first, then)),
        2 => Just(Step::Undo),
        1 => Just(Step::Redo),
    ]
}

#[test]
fn surviving_random_moves_around_a_table_keep_saved_table_xml_aligned() {
    let grew = AtomicUsize::new(0);
    let shrank = AtomicUsize::new(0);
    let shifted_cols = AtomicUsize::new(0);
    let undos = AtomicUsize::new(0);
    let filled = AtomicUsize::new(0);

    let config = ProptestConfig {
        // With 40, a run in CI undid 7 edits and the count below asks for 10.
        cases: 100,
        failure_persistence: None,
        ..ProptestConfig::default()
    };
    let mut runner = proptest::test_runner::TestRunner::new(config);
    runner
        .run(
            &prop::collection::vec(safe_step_strategy(), 3..12),
            |steps| {
                let dir = tempfile::tempdir().unwrap();
                let path = dir.path().join("safe_prop.xlsx");
                write_table_book(&path);
                let mut book = open_xlsx(&path).unwrap().workbook;
                let mut history = vec![ModelTable::initial()];
                let mut redo: Vec<ModelTable> = Vec::new();

                for step in steps {
                    let cur = history.last().unwrap().clone();
                    let inside = matches!(step, SafeStep::InsertRowInside { .. });
                    let op = match step {
                        SafeStep::InsertRowAbove(count) => Some(LineOp {
                            axis: LineAxis::Row,
                            change: LineChange::Insert,
                            at: 0,
                            count,
                        }),
                        SafeStep::InsertRowInside { offset, count } => {
                            let span = cur.r2 - cur.r1;
                            let at = cur.r1 + 1 + (offset % span);
                            grew.fetch_add(1, Ordering::Relaxed);
                            Some(LineOp {
                                axis: LineAxis::Row,
                                change: LineChange::Insert,
                                at,
                                count,
                            })
                        }
                        SafeStep::InsertRowBelow(count) => Some(LineOp {
                            axis: LineAxis::Row,
                            change: LineChange::Insert,
                            at: cur.r2 + 1,
                            count,
                        }),
                        SafeStep::DeleteRowAbove if cur.r1 > 0 => Some(LineOp {
                            axis: LineAxis::Row,
                            change: LineChange::Delete,
                            at: 0,
                            count: 1,
                        }),
                        SafeStep::DeleteRowInside(offset) if cur.data_filled.len() > 1 => {
                            let at = cur.r1 + 1 + (offset % (cur.data_filled.len() as u32));
                            shrank.fetch_add(1, Ordering::Relaxed);
                            Some(LineOp {
                                axis: LineAxis::Row,
                                change: LineChange::Delete,
                                at,
                                count: 1,
                            })
                        }
                        SafeStep::DeleteRowBelow => Some(LineOp {
                            axis: LineAxis::Row,
                            change: LineChange::Delete,
                            at: cur.r2 + 1,
                            count: 1,
                        }),
                        SafeStep::InsertColLeft(count) => {
                            shifted_cols.fetch_add(1, Ordering::Relaxed);
                            Some(LineOp {
                                axis: LineAxis::Column,
                                change: LineChange::Insert,
                                at: 0,
                                count: u32::from(count),
                            })
                        }
                        SafeStep::InsertColRight(count) => Some(LineOp {
                            axis: LineAxis::Column,
                            change: LineChange::Insert,
                            at: cur.c2 + 1,
                            count: u32::from(count),
                        }),
                        SafeStep::DeleteColLeft if cur.c1 > 0 => {
                            shifted_cols.fetch_add(1, Ordering::Relaxed);
                            Some(LineOp {
                                axis: LineAxis::Column,
                                change: LineChange::Delete,
                                at: 0,
                                count: 1,
                            })
                        }
                        SafeStep::DeleteColRight => Some(LineOp {
                            axis: LineAxis::Column,
                            change: LineChange::Delete,
                            at: cur.c2 + 1,
                            count: 1,
                        }),
                        SafeStep::Undo => {
                            if history.len() > 1 {
                                book.undo().unwrap();
                                redo.push(history.pop().unwrap());
                                undos.fetch_add(1, Ordering::Relaxed);
                            }
                            None
                        }
                        SafeStep::Redo => {
                            if let Some(next) = redo.pop() {
                                book.redo().unwrap();
                                history.push(next);
                            }
                            None
                        }
                        _ => None,
                    };
                    if let Some(op) = op {
                        run_move(&mut book, op);
                        if inside {
                            verify_rows_take_the_calculated_formula(&book, &cur, op)?;
                            filled.fetch_add(1, Ordering::Relaxed);
                        }
                        history.push(cur.apply(op).unwrap());
                        redo.clear();
                    }
                }

                verify_cells_read_as_after_a_load(&book, dir.path())?;
                verify_formulas_keep_naming_the_table(&book)?;
                verify_saved_matches_model(&book, &path, SaveTarget::Document, history.last())
            },
        )
        .unwrap();

    let (g, s, c, u, f) = (
        grew.load(Ordering::Relaxed),
        shrank.load(Ordering::Relaxed),
        shifted_cols.load(Ordering::Relaxed),
        undos.load(Ordering::Relaxed),
        filled.load(Ordering::Relaxed),
    );
    let _ = writeln!(
        std::io::stderr(),
        "table_shift_property (surviving): grew={g} shrank={s} shifted_cols={c} undos={u} filled={f}"
    );
    assert!(g >= 10, "grew={g}");
    assert!(s >= 10, "shrank={s}");
    assert!(c >= 10, "shifted_cols={c}");
    assert!(u >= 10, "undos={u}");
    assert!(f >= 10, "filled={f}");
}

#[test]
fn unconstrained_random_moves_match_the_model_on_shift_and_fallback_drop() {
    let shifted = AtomicUsize::new(0);
    let dropped = AtomicUsize::new(0);
    let joined = AtomicUsize::new(0);

    let config = ProptestConfig {
        // About one case in five drops the table: with 40, one run in 23 had fewer than 5.
        cases: 100,
        failure_persistence: None,
        ..ProptestConfig::default()
    };
    let mut runner = proptest::test_runner::TestRunner::new(config);
    runner
        .run(&prop::collection::vec(any_step_strategy(), 1..8), |steps| {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("mixed_prop.xlsx");
            write_table_book(&path);
            let mut book = open_xlsx(&path).unwrap().workbook;
            let mut history: Vec<Option<ModelTable>> = vec![Some(ModelTable::initial())];
            let mut redo: Vec<Option<ModelTable>> = Vec::new();

            for step in steps {
                let current = history.last().unwrap().clone();
                match step {
                    Step::Move(op) => {
                        run_move(&mut book, op);
                        history.push(current.and_then(|t| t.apply(op)));
                        redo.clear();
                    }
                    Step::Joined(first, then) => {
                        book.as_one_undo_step(|book| {
                            run_move(book, first);
                            run_move(book, then);
                            Ok(())
                        })
                        .unwrap();
                        joined.fetch_add(1, Ordering::Relaxed);
                        history.push(
                            current
                                .and_then(|t| t.apply(first))
                                .and_then(|t| t.apply(then)),
                        );
                        redo.clear();
                    }
                    Step::Undo => {
                        if history.len() > 1 {
                            book.undo().unwrap();
                            redo.push(history.pop().unwrap());
                        }
                    }
                    Step::Redo => {
                        if let Some(next) = redo.pop() {
                            book.redo().unwrap();
                            history.push(next);
                        }
                    }
                }
            }

            verify_cells_read_as_after_a_load(&book, dir.path())?;
            let expected = history.last().unwrap().as_ref();
            if expected.is_some() {
                shifted.fetch_add(1, Ordering::Relaxed);
            } else {
                dropped.fetch_add(1, Ordering::Relaxed);
            }
            verify_saved_matches_model(&book, &path, SaveTarget::Document, expected)
        })
        .unwrap();

    let (sh, dr, jo) = (
        shifted.load(Ordering::Relaxed),
        dropped.load(Ordering::Relaxed),
        joined.load(Ordering::Relaxed),
    );
    let _ = writeln!(
        std::io::stderr(),
        "table_shift_property (mixed): shifted={sh} dropped={dr} joined={jo}"
    );
    assert!(dr >= 5, "dropped={dr}");
    assert!(jo >= 10, "joined={jo}");
}

// The step's undo must give back what its first move found, also when only a later move
// of the step changed the table.
#[test]
fn undoing_and_redoing_two_joined_moves_restores_the_table_each_time() {
    let first_left_it = AtomicUsize::new(0);
    let config = ProptestConfig {
        cases: 60,
        failure_persistence: None,
        ..ProptestConfig::default()
    };
    let mut runner = proptest::test_runner::TestRunner::new(config);
    runner
        .run(
            &(any_move_strategy(), any_move_strategy()),
            |(first, then)| {
                let dir = tempfile::tempdir().unwrap();
                let path = dir.path().join("joined_prop.xlsx");
                let check = dir.path().join("check.xlsx");
                write_table_book(&path);
                let mut book = open_xlsx(&path).unwrap().workbook;
                let initial = ModelTable::initial();
                let after_first = initial.apply(first);
                let moved = after_first.clone().and_then(|t| t.apply(then));
                if after_first.as_ref() == Some(&initial) && moved.as_ref() != Some(&initial) {
                    first_left_it.fetch_add(1, Ordering::Relaxed);
                }
                book.as_one_undo_step(|book| {
                    run_move(book, first);
                    run_move(book, then);
                    Ok(())
                })
                .unwrap();
                verify_saved_matches_model(&book, &check, SaveTarget::Copy, moved.as_ref())?;
                book.undo().unwrap();
                verify_saved_matches_model(&book, &check, SaveTarget::Copy, Some(&initial))?;
                book.redo().unwrap();
                verify_saved_matches_model(&book, &check, SaveTarget::Copy, moved.as_ref())?;
                book.undo().unwrap();
                verify_saved_matches_model(&book, &check, SaveTarget::Copy, Some(&initial))
            },
        )
        .unwrap();
    let left = first_left_it.load(Ordering::Relaxed);
    assert!(left >= 1, "first_left_it={left}");
}

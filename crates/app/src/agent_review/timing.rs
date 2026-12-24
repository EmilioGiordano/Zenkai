use std::hint::black_box;
use std::time::{Duration, Instant};

use zenkai_types::{ColIdx, RowIdx, WorkbookId};

use super::*;
use crate::document::{Document, Edit, run_batch_serving};
use crate::spaces::SpaceId;

const SHEET: SheetId = SheetId(0);
const FORMULAS: u32 = 100_000;

fn at(row: u32, col: u16) -> CellPos {
    CellPos::new(RowIdx::new(row).unwrap(), ColIdx::new(col).unwrap())
}

// Column B holds as many formulas whatever part of them an agent wrote over.
fn opened(pending: u32) -> Document {
    let formulas = |count: u32, times: u32| -> Vec<Vec<String>> {
        (1..=count)
            .map(|row| vec![format!("=A{row}*{times}")])
            .collect()
    };
    let mut workbook = Workbook::new_empty().unwrap();
    workbook
        .set_inputs(SHEET, at(0, 1), &formulas(FORMULAS, 2))
        .unwrap();
    let written = (pending > 0).then(|| {
        let block = Range::new(at(0, 1), at(pending - 1, 1));
        let before = cells_in(&workbook, SHEET, block);
        workbook
            .set_inputs(SHEET, at(0, 1), &formulas(pending, 3))
            .unwrap();
        let changes = changes_since(&workbook, SHEET, before);
        Written::now(&workbook, SHEET, changes)
    });
    let mut document = Document::new(WorkbookId(0), SpaceId(0), 1, workbook, None, Vec::new());
    if let Some(written) = written {
        let [agent, sheet, write] = ["agent", "Sheet1", "write"].map(str::to_string);
        document.review.record(agent, sheet, write, written);
    }
    timed(&mut document, |_| Box::new(|_| Ok(())));
    assert_eq!(document.review.marks(SHEET).len(), pending as usize);
    document
}

// The whole batch, and the part of it on the UI thread, without what the grid does.
fn timed(document: &mut Document, edit: impl FnOnce(&mut Document) -> Edit) -> [Duration; 2] {
    let started = Instant::now();
    let edit = edit(document);
    assert!(document.queue_user_edit(edit).is_ok());
    let (shared, edits) = document.take_batch().unwrap();
    let before = started.elapsed();
    assert!(run_batch_serving(&shared, edits, None).is_empty());
    let ended = Instant::now();
    assert!(document.finish_batch(document.generation()));
    let caught_up = document.finish_review();
    if caught_up
        .as_ref()
        .is_some_and(|review| review.marks_changed)
    {
        black_box(document.review.marks(SHEET));
    }
    [started.elapsed(), before + ended.elapsed()]
}

fn reject_all(document: &mut Document) -> Edit {
    let Some(changes) = document.review.current().cloned() else {
        return Box::new(|_| Ok(()));
    };
    document.review.read_every_cell_next();
    Box::new(move |workbook| changes.reject(workbook))
}

#[test]
#[ignore = "timing; run in release and alone, with --nocapture"]
fn time_of_a_batch_with_pending_agent_changes() {
    for pending in [0, FORMULAS] {
        let mut document = opened(pending);
        let report = |name: &str, [whole, on_ui]: [Duration; 2]| {
            eprintln!("{pending} pending, {name}: {whole:?} in all, {on_ui:?} on the UI thread");
        };
        let edited = timed(&mut document, |_| {
            Box::new(|workbook| workbook.set_input(SHEET, at(0, 3), "1"))
        });
        report("a cell edit", edited);
        let inserted = timed(&mut document, |_| {
            Box::new(|workbook| workbook.insert_rows(SHEET, RowIdx::clamped(0), 1))
        });
        report("a row inserted at the top", inserted);
        assert_eq!(document.review.marks(SHEET).len(), pending as usize);
        report("Reject all", timed(&mut document, reject_all));
        assert!(document.review.is_empty());
    }
}

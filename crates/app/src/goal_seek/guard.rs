use std::fs;
use std::sync::atomic::AtomicBool;

use zenkai_engine::{Engine, GoalSeek, SaveTarget, Workbook, save_xlsx};
use zenkai_types::{CellPos, SheetId, WorkbookId};

use crate::document::{Document, FileJob, read_shared, write_snapshot};
use crate::spaces::SpaceId;

const SHEET: SheetId = SheetId(0);

fn at(a1: &str) -> CellPos {
    CellPos::parse_a1(a1).unwrap()
}

fn loan_document() -> Document {
    let mut workbook = Workbook::new_empty().unwrap();
    for (cell, text) in [
        ("B1", "0.06"),
        ("B2", "60"),
        ("B3", "20000"),
        ("B4", "=PMT(B1/12,B2,B3)"),
    ] {
        workbook.set_input(SHEET, at(cell), text).unwrap();
    }
    Document::new(WorkbookId(0), SpaceId(0), 1, workbook, None, Vec::new())
}

// Trial values live in a copy of the workbook, so while the dialog is open, after Cancel, and
// for any autosave, recovery copy or save in between, the document is what it was.
#[test]
fn a_solve_leaves_the_document_clean_and_no_copy_of_it_holds_a_trial_value() {
    let document = loan_document();
    let shared = document.begin_read().unwrap();
    let request = GoalSeek {
        sheet: SHEET,
        set: at("B4"),
        target: -400.0,
        change: at("B1"),
    };

    let end = read_shared(&shared)
        .goal_seek(request, &AtomicBool::new(false))
        .unwrap();

    assert!(end.found);
    assert!(!document.dirty);
    assert_eq!(document.edit_count(), 0);
    assert!(!document.has_pending());
    assert!(!document.needs_recovery());
    assert!(document.since_last_edit().is_none());
    let folder = tempfile::tempdir().unwrap();
    for (name, kind) in [
        ("recovery.xlsx", SaveTarget::Copy),
        ("saved.xlsx", SaveTarget::Document),
    ] {
        let target = folder.path().join(name);
        write_snapshot(&shared, FileJob::Autosaving, &target, kind, save_xlsx).unwrap();
        let reopened = Workbook::from_xlsx_bytes(&fs::read(&target).unwrap(), name).unwrap();
        assert_eq!(reopened.input(SHEET, at("B1")), "0.06", "{name}");
        let payment = reopened.cell(SHEET, at("B4")).number.unwrap();
        assert!((payment + 386.656).abs() < 0.001, "{name}: {payment}");
    }
    assert_eq!(
        read_shared(&shared).input(SHEET, at("B1")),
        "0.06",
        "the live workbook"
    );
}

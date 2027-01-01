use std::cell::Cell;

use zenkai_types::{CellPos, CellStyle, Range, SheetId};

use super::*;
use crate::file::open_xlsx;
use crate::save::{SaveTarget, save_xlsx};
use crate::workbook::Engine;

const SHEET: SheetId = SheetId(0);

fn areas(sqref: &str) -> Vec<Range> {
    areas::parse_sqref(sqref).unwrap()
}

fn column_a(values: &[&str]) -> Workbook {
    let mut book = Workbook::new_empty().unwrap();
    let rows: Vec<Vec<String>> = values.iter().map(|v| vec![v.to_string()]).collect();
    book.set_inputs(SHEET, CellPos::default(), &rows).unwrap();
    book
}

fn rule_passes(book: &Workbook) -> u64 {
    book.model.get_model().conditional_formatting_evaluations()
}

// Twenty rules inside A1:A3 and ten reaching past it, all different so none is refused.
fn many_rules() -> Workbook {
    let mut book = column_a(&["1", "2", "3", "4"]);
    for value in 0..30 {
        let sqref = if value < 20 { "A1:A3" } else { "A1:A9" };
        let rule = HighlightRule::GreaterThan(value.to_string());
        book.add_highlight_rule(SHEET, &areas(sqref), &rule, Preset::LightRedFill, || false)
            .unwrap();
    }
    book
}

#[test]
fn clearing_many_rules_evaluates_the_rules_once() {
    let mut book = many_rules();
    let before = rule_passes(&book);
    let cleared = book.clear_rules(SHEET, &areas("A1:A3"), || false).unwrap();
    assert_eq!((cleared.removed, cleared.trimmed), (20, 10));
    assert_eq!(rule_passes(&book), before + 1);
}

#[test]
fn adding_a_rule_evaluates_the_rules_once() {
    let mut book = many_rules();
    let before = rule_passes(&book);
    let rule = HighlightRule::LessThan("9".to_string());
    let added = book
        .add_highlight_rule(SHEET, &areas("A1:A4"), &rule, Preset::RedText, || false)
        .unwrap();
    assert_eq!(added, RuleAdded::Added);
    assert_eq!(rule_passes(&book), before + 1);
}

fn sheet_state(book: &Workbook) -> (String, Vec<CellStyle>) {
    let sheet = &book.model.get_model().workbook.worksheets[0];
    let styles = Range::parse_a1("A1:A9")
        .unwrap()
        .positions()
        .map(|at| book.shown_style(SHEET, at).unwrap())
        .collect();
    (format!("{:?}", sheet.conditional_formatting), styles)
}

// Raised from its `stop_at + 1`th check on, as a cancel arriving at that point would be.
fn cancel_after(stop_at: usize) -> impl Fn() -> bool {
    let checks = Cell::new(0);
    move || {
        checks.set(checks.get() + 1);
        checks.get() > stop_at
    }
}

#[test]
fn a_cancel_anywhere_in_a_clear_leaves_the_rules_undo_and_redo_as_they_were() {
    let mut book = many_rules();
    let (before, depth) = (sheet_state(&book), book.undo_depth());
    let checks = Cell::new(0);
    let count_checks = || {
        checks.set(checks.get() + 1);
        false
    };
    book.clear_rules(SHEET, &areas("A1:A3"), count_checks)
        .unwrap();
    // One check per rule the plan reads, one per change the write makes and one once the
    // rules are evaluated, the last before the step is recorded.
    assert_eq!(checks.get(), 30 + 30 + 1);
    let cleared = sheet_state(&book);
    book.undo().unwrap();
    assert_eq!(sheet_state(&book), before);

    for stop_at in 0..checks.get() {
        let stopped = book.clear_rules(SHEET, &areas("A1:A3"), cancel_after(stop_at));
        assert!(
            matches!(stopped, Err(EngineError::Cancelled)),
            "cancel after {stop_at} checks"
        );
        assert_eq!(sheet_state(&book), before, "cancel after {stop_at} checks");
        assert_eq!(book.undo_depth(), depth, "cancel after {stop_at} checks");
        assert!(book.model.can_redo(), "cancel after {stop_at} checks");
    }
    book.redo().unwrap();
    assert_eq!(
        sheet_state(&book),
        cleared,
        "the undone clear is still there to redo"
    );
    book.undo().unwrap();
    book.undo().unwrap();
    let rules = &book.model.get_model().workbook.worksheets[0].conditional_formatting;
    assert_eq!(rules.len(), 29, "the step before is still the last add");
}

#[test]
fn a_cancel_stops_the_outlook_read() {
    let book = many_rules();
    let read = book.clear_rules_outlook(SHEET, &areas("A1:A3"), cancel_after(10));
    assert!(matches!(read, Err(EngineError::Cancelled)));
}

#[test]
fn a_cancel_while_the_rules_are_compared_adds_nothing() {
    let mut book = many_rules();
    let (before, depth) = (sheet_state(&book), book.undo_depth());
    let rule = HighlightRule::LessThan("9".to_string());
    let added = book.add_highlight_rule(
        SHEET,
        &areas("A1:A4"),
        &rule,
        Preset::RedText,
        cancel_after(10),
    );
    assert!(matches!(added, Err(EngineError::Cancelled)));
    assert_eq!(sheet_state(&book), before);
    assert_eq!(book.undo_depth(), depth);
}

#[test]
fn a_cancel_after_the_new_rule_is_evaluated_keeps_the_redo_list() {
    let mut book = many_rules();
    book.undo().unwrap();
    let (before, depth) = (sheet_state(&book), book.undo_depth());
    let passes = rule_passes(&book);
    let rule = HighlightRule::LessThan("9".to_string());
    // One check per rule compared, then the one after the evaluation.
    let added = book.add_highlight_rule(
        SHEET,
        &areas("A1:A4"),
        &rule,
        Preset::RedText,
        cancel_after(29),
    );
    assert!(matches!(added, Err(EngineError::Cancelled)));
    assert_eq!(
        rule_passes(&book),
        passes + 2,
        "evaluated, then evaluated back"
    );
    assert_eq!(sheet_state(&book), before);
    assert_eq!(book.undo_depth(), depth);
    assert!(book.model.can_redo());
    book.redo().unwrap();
    let rules = &book.model.get_model().workbook.worksheets[0].conditional_formatting;
    assert_eq!(rules.len(), 30);
}

#[test]
fn a_clear_inside_an_open_edit_group_is_refused_and_records_nothing() {
    let mut book = many_rules();
    book.undo().unwrap();
    let (before, depth) = (sheet_state(&book), book.undo_depth());
    book.model
        .edit_keeping_cells(|model| model.begin_edit_group())
        .unwrap();
    let cleared = book.clear_rules(SHEET, &areas("A1:A3"), || false);
    book.model
        .edit_keeping_cells(|model| model.end_edit_group())
        .unwrap();
    assert!(cleared.is_err(), "a rule command never joins an open group");
    assert_eq!(sheet_state(&book), before);
    assert_eq!(book.undo_depth(), depth);
    assert!(book.model.can_redo());
}

fn save(book: &Workbook, path: &std::path::Path) {
    save_xlsx(book.save_snapshot(path, SaveTarget::Document).unwrap()).unwrap();
}

#[test]
fn undoing_a_sheet_deletion_saves_its_rules() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("rules.xlsx");
    let mut source = column_a(&["10", "50", "30", "70"]);
    source.add_sheet().unwrap();
    let rule = HighlightRule::GreaterThan("40".to_string());
    source
        .add_highlight_rule(SHEET, &areas("A1:A8"), &rule, Preset::LightRedFill, || {
            false
        })
        .unwrap();
    save(&source, &path);

    let mut book = open_xlsx(&path).unwrap().workbook;
    let before = sheet_state(&book);
    assert_ne!(before.1[0].fill, before.1[1].fill);
    book.delete_sheet(SHEET).unwrap();
    book.undo().unwrap();
    assert_eq!(sheet_state(&book), before);
    book.redo().unwrap();
    book.undo().unwrap();
    assert_eq!(sheet_state(&book), before);

    save(&book, &path);
    let reopened = open_xlsx(&path).unwrap().workbook;
    assert_eq!(sheet_state(&reopened), before);
}

#[test]
fn rules_left_out_for_their_memory_are_saved_as_they_were() {
    let dir = tempfile::tempdir().unwrap();
    let path = |left_out: usize| dir.path().join(format!("without-{left_out}.xlsx"));
    let save_within = |limit: u64, left_out: usize| {
        let mut book = column_a(&["5"; 300]);
        book.limit_rule_results(limit);
        for value in ["1", "2"] {
            let rule = HighlightRule::GreaterThan(value.to_string());
            book.add_highlight_rule(
                SHEET,
                &areas("A1:A300"),
                &rule,
                Preset::LightRedFill,
                || false,
            )
            .unwrap();
        }
        assert_eq!(book.conditional_formatting_rules_left_out(), left_out);
        save(&book, &path(left_out));
        sheet_part(&path(left_out))
    };
    let whole = save_within(u64::MAX, 0);
    assert_eq!(whole.matches("<cfRule").count(), 2);
    assert_eq!(save_within(0, 2), whole);
    let reopened = open_xlsx(&path(2)).unwrap().workbook;
    assert_eq!(reopened.conditional_formatting_rules_left_out(), 0);
    let fill = |a1: &str| reopened.shown_style(SHEET, CellPos::parse_a1(a1).unwrap());
    assert_ne!(fill("A300").unwrap().fill, fill("B300").unwrap().fill);
}

fn sheet_part(path: &std::path::Path) -> String {
    let mut archive = zip::ZipArchive::new(std::fs::File::open(path).unwrap()).unwrap();
    let mut part = String::new();
    std::io::Read::read_to_string(
        &mut archive.by_name("xl/worksheets/sheet1.xml").unwrap(),
        &mut part,
    )
    .unwrap();
    part
}

#[test]
fn a_rule_calling_a_newer_function_is_saved_as_excel_reads_it() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("prefixes.xlsx");
    let mut source = column_a(&["10", "50"]);
    let rule = HighlightRule::GreaterThan("=DAYS(40,1)".to_string());
    source
        .add_highlight_rule(SHEET, &areas("A1:A8"), &rule, Preset::LightRedFill, || {
            false
        })
        .unwrap();
    let written = "<formula>_xlfn.DAYS(40,1)</formula>";
    save(&source, &path);
    let part = sheet_part(&path);
    assert!(part.contains(written), "{part}");

    let mut book = open_xlsx(&path).unwrap().workbook;
    assert_eq!(sheet_state(&book).1, sheet_state(&source).1);
    book.set_input(SHEET, CellPos::parse_a1("A3").unwrap(), "70")
        .unwrap();
    let edited = sheet_state(&book).1;
    save(&book, &path);
    let part = sheet_part(&path);
    assert!(part.contains(written), "{part}");
    let mut reopened = open_xlsx(&path).unwrap().workbook;
    assert_eq!(sheet_state(&reopened).1, edited);

    let rule = HighlightRule::LessThan("=GAUSS(1)".to_string());
    reopened
        .add_highlight_rule(SHEET, &areas("A1:A8"), &rule, Preset::RedText, || false)
        .unwrap();
    save(&reopened, &path);
    let part = sheet_part(&path);
    for written in [written, "<formula>_xlfn.GAUSS(1)</formula>"] {
        assert!(part.contains(written), "{written} is not in {part}");
    }
}

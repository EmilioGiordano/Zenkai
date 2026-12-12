use gpui_kit::*;
use zenkai_engine::{EngineError, HighlightRule, Preset, Workbook};
use zenkai_types::{Range, SheetId};

use super::Workspace;
use super::condfmt::CondFmt;
use super::condfmt_job::{Command, Written};

fn add_rule_write(
    sheet: SheetId,
    selection: [Range; 1],
    rule: HighlightRule,
    preset: Preset,
) -> impl FnOnce(&mut Workbook, &dyn Fn() -> bool) -> Result<Written, EngineError> + Send + 'static
{
    move |workbook, cancelled| {
        workbook
            .add_highlight_rule(sheet, &selection, &rule, preset, cancelled)
            .map(Written::Rule)
    }
}

impl Workspace {
    pub(super) fn start_condfmt_add(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        rule: HighlightRule,
    ) {
        let CondFmt::Dialog(dialog) = &self.condfmt else {
            return;
        };
        let (preset, sheet, selection) = (dialog.preset, dialog.origin.sheet, dialog.selection);
        self.start_condfmt_job(
            Command::Add,
            add_rule_write(sheet, selection, rule, preset),
            window,
            cx,
        );
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};

    use zenkai_engine::{Engine, HighlightRule, Preset, RuleAdded, Workbook};
    use zenkai_types::{CellPos, Range, SheetId};

    use super::add_rule_write;
    use crate::view::condfmt_job::{Outcome, Slot, Written, apply, edit};

    const SHEET: SheetId = SheetId(0);

    fn pos(a1: &str) -> CellPos {
        CellPos::parse_a1(a1).unwrap()
    }

    fn column(values: &[&str]) -> Workbook {
        let mut book = Workbook::new_empty().unwrap();
        let rows: Vec<Vec<String>> = values.iter().map(|value| vec![value.to_string()]).collect();
        book.set_inputs(SHEET, CellPos::default(), &rows).unwrap();
        book
    }

    fn highlighted(book: &Workbook, a1: &str) -> bool {
        book.shown_style(SHEET, pos(a1)).unwrap().fill.is_some()
    }

    fn run(book: &mut Workbook, stop: &Arc<AtomicBool>, value: &str) -> (Outcome, bool) {
        let slot = Slot::new();
        let queued = edit(
            slot.clone(),
            Arc::clone(stop),
            add_rule_write(
                SHEET,
                [Range::parse_a1("A1:A2").unwrap()],
                HighlightRule::GreaterThan(value.to_string()),
                Preset::LightRedFill,
            ),
        );
        let result = queued(book);
        (slot.read(), result.is_ok())
    }

    #[test]
    fn the_queued_add_writes_the_rule_once_and_one_undo_removes_it() {
        let mut book = column(&["1", "20"]);
        let stop = Arc::new(AtomicBool::new(false));
        assert_eq!(
            run(&mut book, &stop, "10"),
            (Outcome::Written(Written::Rule(RuleAdded::Added)), true)
        );
        assert!(highlighted(&book, "A2") && !highlighted(&book, "A1"));
        assert_eq!(
            run(&mut book, &stop, "10"),
            (
                Outcome::Written(Written::Rule(RuleAdded::AlreadyThere)),
                true
            )
        );
        book.undo().unwrap();
        assert!(!highlighted(&book, "A2"));
    }

    #[test]
    fn a_cancel_before_the_queued_add_runs_writes_nothing() {
        let mut book = column(&["1", "20"]);
        let stop = Arc::new(AtomicBool::new(false));
        stop.store(true, Ordering::Relaxed);
        assert_eq!(run(&mut book, &stop, "10"), (Outcome::Cancelled, true));
        assert!(!highlighted(&book, "A2"));
    }

    #[test]
    fn a_rule_the_engine_refuses_fails_the_edit_and_writes_nothing() {
        let mut book = column(&["1", "20"]);
        let stop = Arc::new(AtomicBool::new(false));
        assert_eq!(run(&mut book, &stop, ""), (Outcome::Failed, false));
        assert!(!highlighted(&book, "A2"));
    }

    #[test]
    fn a_cancel_that_arrives_while_the_real_add_writes_takes_the_rule_back() {
        let mut book = column(&["1", "20"]);
        let depth = book.undo_depth();
        let calls = Cell::new(0);
        let (outcome, result) = apply(
            &mut book,
            || {
                calls.set(calls.get() + 1);
                calls.get() > 1
            },
            add_rule_write(
                SHEET,
                [Range::parse_a1("A1:A2").unwrap()],
                HighlightRule::GreaterThan("10".to_string()),
                Preset::LightRedFill,
            ),
        );
        assert_eq!(outcome, Outcome::Cancelled);
        assert!(result.is_ok());
        assert!(!highlighted(&book, "A2"));
        assert_eq!(book.undo_depth(), depth);
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use zenkai_engine::{Engine, HighlightRule, Preset, RuleAdded, Workbook};
    use zenkai_types::{CellPos, CellStyle, Range, SheetId};

    use super::add_rule_write;
    use crate::view::condfmt_job::{Outcome, Written, apply};

    const SHEET: SheetId = SheetId(0);

    fn pos(a1: &str) -> CellPos {
        CellPos::parse_a1(a1).unwrap()
    }

    fn column() -> [Range; 1] {
        [Range::parse_a1("A1:A3").unwrap()]
    }

    fn shown(book: &Workbook) -> Vec<CellStyle> {
        column()[0]
            .positions()
            .map(|at| book.shown_style(SHEET, at).unwrap())
            .collect()
    }

    // Two rules already on the sheet and a redo waiting.
    fn ruled_column() -> Workbook {
        let mut book = Workbook::new_empty().unwrap();
        let rows: Vec<Vec<String>> = ["1", "20", "3"].map(|v| vec![v.to_string()]).to_vec();
        book.set_inputs(SHEET, CellPos::default(), &rows).unwrap();
        for value in ["2", "4"] {
            let rule = HighlightRule::LessThan(value.to_string());
            book.add_highlight_rule(SHEET, &column(), &rule, Preset::RedText, || false)
                .unwrap();
        }
        book.set_input(SHEET, pos("C1"), "5").unwrap();
        book.undo().unwrap();
        book
    }

    fn redo_waits(book: &mut Workbook) -> bool {
        book.redo().unwrap();
        let waited = book.input(SHEET, pos("C1")) == "5";
        book.undo().unwrap();
        waited
    }

    // The checks: one before the write, one per rule compared, one once the rules are
    // evaluated, and the last after the write returns. A cancel the engine sees keeps the
    // redo list.
    #[test]
    fn a_cancel_inside_the_real_add_keeps_the_rules_and_the_redo_waiting() {
        let mut book = ruled_column();
        let (before, depth) = (shown(&book), book.undo_depth());
        let rule = HighlightRule::GreaterThan("10".to_string());
        for stop_at in 0..4 {
            let calls = Cell::new(0);
            let (outcome, result) = apply(
                &mut book,
                || {
                    calls.set(calls.get() + 1);
                    calls.get() > stop_at
                },
                add_rule_write(SHEET, column(), rule.clone(), Preset::LightRedFill),
            );
            assert_eq!(outcome, Outcome::Cancelled, "cancel after {stop_at} checks");
            assert!(result.is_ok());
            assert_eq!(shown(&book), before, "cancel after {stop_at} checks");
            assert_eq!(book.undo_depth(), depth, "cancel after {stop_at} checks");
            assert!(redo_waits(&mut book), "cancel after {stop_at} checks");
        }
        let (outcome, _) = apply(
            &mut book,
            || false,
            add_rule_write(SHEET, column(), rule, Preset::LightRedFill),
        );
        assert_eq!(outcome, Outcome::Written(Written::Rule(RuleAdded::Added)));
        assert_ne!(shown(&book), before);
    }
}

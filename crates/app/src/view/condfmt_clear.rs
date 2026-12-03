use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use gpui_kit::*;
use zenkai_engine::{ClearedRules, EngineError, Workbook};
use zenkai_i18n::t;
use zenkai_types::{Range, SheetId};

use super::condfmt::CondFmt;
use super::condfmt_job::{Command, Written};
use super::remove_duplicates::Origin;
use super::{Severity, Workspace};
use crate::document;
use crate::job_pill::LongJob;

pub(super) struct Alert {
    pub(super) origin: Origin,
    pub(super) selection: [Range; 1],
    pub(super) outlook: ClearedRules,
    pub(super) focus: FocusHandle,
    pub(super) cancel_focus: FocusHandle,
    pub(super) ok_focus: FocusHandle,
}

// The rules the selection touches are being read on the worker; `cancel` doubles as the token
// that tells the result of this read from one of an older, cancelled read.
pub(super) struct Reading {
    pub(super) origin: Origin,
    pub(super) selection: [Range; 1],
    pub(super) cancel: Arc<AtomicBool>,
}

fn clear_rules_write(
    sheet: SheetId,
    selection: [Range; 1],
) -> impl FnOnce(&mut Workbook) -> Result<Written, EngineError> + Send + 'static {
    move |workbook| {
        workbook
            .clear_rules(sheet, &selection)
            .map(Written::Cleared)
    }
}

#[derive(Debug, PartialEq, Eq)]
enum AfterOutlook {
    NothingToClear,
    Clear,
    Ask,
}

// Rules Zenkai cannot make itself are only removed or trimmed after the user agrees.
fn after_outlook(outlook: &ClearedRules) -> AfterOutlook {
    if outlook.removed == 0 && outlook.trimmed == 0 {
        AfterOutlook::NothingToClear
    } else if outlook.others.is_empty() {
        AfterOutlook::Clear
    } else {
        AfterOutlook::Ask
    }
}

impl Workspace {
    pub(super) fn open_clear_condfmt(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match &self.condfmt {
            CondFmt::Dialog(_) | CondFmt::Alert(_) => return,
            CondFmt::Reading(_) | CondFmt::Working(_) => {
                self.notify(Severity::Info, t!("condfmt.ignored_while_busy"), cx);
                return;
            }
            CondFmt::Idle => {}
        }
        if !self.condfmt_guard(cx) {
            return;
        }
        let Some(document) = self.documents.sheet_on_screen() else {
            return;
        };
        if document.read_only {
            self.notify(Severity::Warning, t!("notice.read_only_refused"), cx);
            return;
        }
        let Some(shared) = document.begin_read() else {
            self.notify(Severity::Warning, t!("notice.still_calculating"), cx);
            return;
        };
        let selection = self.grid.read(cx).selection();
        let ranges = [selection.range()];
        let (origin, sheet) = (Origin::of(document, selection), document.sheet);
        let cancel = Arc::new(AtomicBool::new(false));
        let token = Arc::clone(&cancel);
        self.condfmt = CondFmt::Reading(Box::new(Reading {
            origin,
            selection: ranges,
            cancel,
        }));
        self.start_long_job(LongJob::ClearingRules, cx);
        cx.spawn_in(window, async move |this, cx| {
            let outlook =
                cx.background_executor()
                    .spawn(async move {
                        document::read_shared(&shared).clear_rules_outlook(sheet, &ranges)
                    })
                    .await;
            let update = this.update_in(cx, |this, window, cx| {
                this.finish_clear_outlook(&token, outlook, window, cx)
            });
            if let Err(error) = update {
                tracing::debug!(%error, "workspace closed while the rules were read");
            }
        })
        .detach();
    }

    fn finish_clear_outlook(
        &mut self,
        token: &Arc<AtomicBool>,
        outlook: Result<ClearedRules, EngineError>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !matches!(&self.condfmt, CondFmt::Reading(reading) if Arc::ptr_eq(&reading.cancel, token))
        {
            return;
        }
        let CondFmt::Reading(reading) = std::mem::take(&mut self.condfmt) else {
            return;
        };
        self.end_long_job(LongJob::ClearingRules, cx);
        let Reading {
            origin, selection, ..
        } = *reading;
        let current = self
            .documents
            .active()
            .is_some_and(|document| origin.is_current(document));
        if !current {
            self.focus_grid(window, cx);
            self.notify(Severity::Warning, t!("condfmt.clear_stale"), cx);
            return;
        }
        let outlook = match outlook {
            Ok(outlook) => outlook,
            Err(error) => {
                self.focus_grid(window, cx);
                self.notify(Severity::Error, error.to_string(), cx);
                return;
            }
        };
        match after_outlook(&outlook) {
            AfterOutlook::NothingToClear => {
                self.focus_grid(window, cx);
                self.notify(
                    Severity::Info,
                    t!("condfmt.nothing_to_clear", range = selection[0].to_string()),
                    cx,
                );
            }
            AfterOutlook::Clear => self.start_clear_condfmt(origin.sheet, selection, window, cx),
            AfterOutlook::Ask => {
                self.condfmt = CondFmt::Alert(Box::new(Alert {
                    origin,
                    selection,
                    outlook,
                    focus: cx.focus_handle(),
                    cancel_focus: cx.focus_handle().tab_stop(true),
                    ok_focus: cx.focus_handle().tab_stop(true),
                }));
                self.focus_condfmt_first(window, cx);
            }
        }
    }

    fn start_clear_condfmt(
        &mut self,
        sheet: SheetId,
        selection: [Range; 1],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.start_condfmt_job(
            Command::Clear,
            clear_rules_write(sheet, selection),
            window,
            cx,
        ) {
            self.focus_grid(window, cx);
        }
    }

    pub(super) fn confirm_clear_condfmt(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let CondFmt::Alert(alert) = &self.condfmt else {
            return;
        };
        let (origin, selection) = (alert.origin, alert.selection);
        self.condfmt = CondFmt::Idle;
        let current = self
            .documents
            .active()
            .is_some_and(|document| origin.is_current(document));
        if current {
            self.start_clear_condfmt(origin.sheet, selection, window, cx);
        } else {
            self.focus_grid(window, cx);
            self.notify(Severity::Warning, t!("condfmt.clear_stale"), cx);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::AtomicBool;

    use zenkai_engine::{ClearedRules, Engine, HighlightRule, OtherRule, Preset, Workbook};
    use zenkai_types::{CellPos, Range, SheetId};

    use super::{AfterOutlook, after_outlook, clear_rules_write};
    use crate::view::condfmt_job::{Outcome, Slot, Written, edit};

    const SHEET: SheetId = SheetId(0);

    fn pos(a1: &str) -> CellPos {
        CellPos::parse_a1(a1).unwrap()
    }

    fn range(a1: &str) -> [Range; 1] {
        [Range::parse_a1(a1).unwrap()]
    }

    fn highlighted_column() -> Workbook {
        let mut book = Workbook::new_empty().unwrap();
        let rows = vec![vec!["1".to_string()], vec!["20".to_string()]];
        book.set_inputs(SHEET, CellPos::default(), &rows).unwrap();
        book.add_highlight_rule(
            SHEET,
            &range("A1:A2"),
            &HighlightRule::GreaterThan("10".to_string()),
            Preset::LightRedFill,
        )
        .unwrap();
        book
    }

    fn highlighted(book: &Workbook) -> bool {
        book.shown_style(SHEET, pos("A2")).unwrap().fill.is_some()
    }

    fn run(book: &mut Workbook, stop: &Arc<AtomicBool>, selection: &str) -> Outcome {
        let slot = Slot::new();
        let queued = edit(
            slot.clone(),
            Arc::clone(stop),
            clear_rules_write(SHEET, range(selection)),
        );
        queued(book).unwrap();
        slot.read()
    }

    #[test]
    fn the_queued_clear_removes_the_rules_and_one_undo_brings_them_back() {
        let mut book = highlighted_column();
        let stop = Arc::new(AtomicBool::new(false));
        let Outcome::Written(Written::Cleared(cleared)) = run(&mut book, &stop, "A1:A2") else {
            panic!("the clear did not report its outcome");
        };
        assert_eq!((cleared.removed, cleared.trimmed), (1, 0));
        assert!(!highlighted(&book));
        book.undo().unwrap();
        assert!(highlighted(&book));
    }

    #[test]
    fn a_selection_inside_a_rule_trims_it_to_the_cells_outside() {
        let mut book = highlighted_column();
        let stop = Arc::new(AtomicBool::new(false));
        let Outcome::Written(Written::Cleared(cleared)) = run(&mut book, &stop, "A1") else {
            panic!("the clear did not report its outcome");
        };
        assert_eq!((cleared.removed, cleared.trimmed), (0, 1));
        assert!(highlighted(&book));
    }

    #[test]
    fn a_cancel_before_the_queued_clear_runs_keeps_every_rule() {
        let mut book = highlighted_column();
        let stop = Arc::new(AtomicBool::new(true));
        assert_eq!(run(&mut book, &stop, "A1:A2"), Outcome::Cancelled);
        assert!(highlighted(&book));
    }

    #[test]
    fn a_clear_the_engine_refuses_fails_the_edit_and_changes_nothing() {
        let mut book = highlighted_column();
        let depth = book.undo_depth();
        let slot = Slot::new();
        let queued = edit(
            slot.clone(),
            Arc::new(AtomicBool::new(false)),
            clear_rules_write(SheetId(9), range("A1:A2")),
        );
        assert!(queued(&mut book).is_err());
        assert_eq!(slot.read(), Outcome::Failed);
        assert!(highlighted(&book));
        assert_eq!(book.undo_depth(), depth);
    }

    #[test]
    fn the_read_outlook_decides_between_nothing_clearing_and_asking() {
        let outlook = |removed, trimmed, others| ClearedRules {
            removed,
            trimmed,
            others,
        };
        assert_eq!(
            after_outlook(&outlook(0, 0, Vec::new())),
            AfterOutlook::NothingToClear
        );
        assert_eq!(
            after_outlook(&outlook(0, 0, vec![(OtherRule::Formula, 1)])),
            AfterOutlook::NothingToClear
        );
        assert_eq!(
            after_outlook(&outlook(1, 0, Vec::new())),
            AfterOutlook::Clear
        );
        assert_eq!(
            after_outlook(&outlook(0, 2, vec![(OtherRule::Top10, 1)])),
            AfterOutlook::Ask
        );
    }
}

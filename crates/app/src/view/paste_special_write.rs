use std::sync::atomic::Ordering;
use std::sync::{Arc, PoisonError};

use gpui_kit::*;
use zenkai_engine::{EngineError, Loss, Workbook};
use zenkai_i18n::t;
use zenkai_types::{Range, SheetId, WorkbookId};

use super::paste_special_run::{CancelPaste, Finished, Outcome, PasteRun, Stage};
use super::{Severity, Workspace};
use crate::document::Document;
use crate::internal_clip::InternalClip;
use crate::internal_clip::special::{Choice, Written};
use crate::job_pill::LongJob;

// What the worker needs of a paste, which outlives the UI's own record of it.
struct Job {
    clip: Arc<InternalClip>,
    cancel: CancelPaste,
    sheet: SheetId,
    runs: Vec<Range>,
    choice: Choice,
}

fn write_of(
    workbook: &mut Workbook,
    job: &Job,
    approved: &[Loss],
) -> Result<Finished, EngineError> {
    let cancel = &job.cancel;
    if cancel.load(Ordering::SeqCst) {
        return Ok(Finished::Cancelled);
    }
    let depth = workbook.undo_depth();
    let written = job
        .clip
        .write(workbook, job.sheet, &job.runs, job.choice, approved, cancel);
    let cancelled = cancel.load(Ordering::SeqCst);
    finished(workbook, job.sheet, depth, written, cancelled)
}

// A cancel that came while it wrote takes back the step past `depth`, as a cancelled filter
// does.
fn finished(
    workbook: &mut Workbook,
    sheet: SheetId,
    depth: usize,
    written: Result<Written, EngineError>,
    cancelled: bool,
) -> Result<Finished, EngineError> {
    match written {
        Ok(Written::Done {
            text_left,
            wrote,
            settled,
        }) => {
            if wrote && cancelled {
                workbook.take_back_past(depth)?;
                return Ok(Finished::Cancelled);
            }
            workbook.log_overwritten(sheet, settled);
            Ok(Finished::Written { text_left })
        }
        Ok(Written::Changed(found)) => Ok(Finished::Changed(found)),
        Err(EngineError::Cancelled) => Ok(Finished::Cancelled),
        Err(error) => Err(error),
    }
}

impl Workspace {
    pub(super) fn write_paste_special(
        &mut self,
        approved: Vec<Loss>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(PasteRun { pasting, .. }) = self.paste_run.take() else {
            return;
        };
        let Some(document) = self.documents.active() else {
            return;
        };
        let current = pasting.origin.is_current(document);
        let mark = document.edit_mark();
        let still_copied = self
            .current_clip(cx)
            .is_some_and(|clip| Arc::ptr_eq(&clip, &pasting.clip));
        if !current || !still_copied {
            self.notify(Severity::Info, pasting.cancelled_text(), cx);
            return;
        }
        let (sheet, target) = (pasting.origin.sheet, pasting.target);
        let clip = pasting.clip.clone();
        // A cut ends with its first paste, as in Excel; a copy stays ready.
        let keep = (!clip.cut).then(|| clip.clone());
        let outcome: Outcome = Arc::default();
        let job_outcome = outcome.clone();
        let (cancel, runs, choice) = (
            pasting.cancel.clone(),
            pasting.runs.clone(),
            pasting.state.choice(),
        );
        let job_on = move |sheet| Job {
            clip,
            cancel,
            sheet,
            runs,
            choice,
        };
        let queued = self.edit_on(sheet, window, cx, move |workbook, sheet| {
            let job = job_on(sheet);
            let (settled, result) = match write_of(workbook, &job, &approved) {
                Ok(finished) => (finished, Ok(())),
                Err(error) => (Finished::Failed, Err(error)),
            };
            *job_outcome.lock().unwrap_or_else(PoisonError::into_inner) = Some(settled);
            result
        });
        if !queued {
            return;
        }
        self.clipboard_source = keep;
        self.grid.update(cx, |grid, cx| {
            grid.set_marquee(&[], cx);
            grid.select(target.start, target.end, cx);
        });
        self.paste_run = Some(PasteRun {
            pasting,
            stage: Stage::Writing { outcome, mark },
        });
        self.start_long_job(LongJob::PastingSpecial, cx);
    }

    // Called when a batch of `id` ends: the paste reports once its own batch has.
    pub(super) fn finish_paste_special(&mut self, id: WorkbookId, cx: &mut Context<Self>) {
        let Some(PasteRun {
            pasting,
            stage: Stage::Writing { outcome, .. },
        }) = &self.paste_run
        else {
            return;
        };
        if pasting.origin.document != id {
            return;
        }
        let queued = self.documents.get(id).is_some_and(Document::has_pending);
        let finished = outcome
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        let Some(finished) = finished else {
            if !queued {
                self.abandon_paste_special(id, cx);
            }
            return;
        };
        let Some(PasteRun {
            pasting,
            stage: Stage::Writing { mark, .. },
        }) = self.paste_run.take()
        else {
            return;
        };
        self.end_long_job(LongJob::PastingSpecial, cx);
        let wrote_nothing = matches!(finished, Finished::Changed(_) | Finished::Cancelled);
        if wrote_nothing
            && let Some(document) = self.documents.get_mut(id)
            && document.forget_unchanged_edit(mark)
        {
            self.retitle = true;
        }
        match finished {
            Finished::Written { text_left } if text_left > 0 => self.notify(
                Severity::Info,
                t!("notice.paste_special_text_left", count = text_left),
                cx,
            ),
            Finished::Written { .. } | Finished::Failed => {}
            Finished::Cancelled => self.notify(Severity::Info, pasting.cancelled_text(), cx),
            Finished::Changed(found) => {
                self.paste_run = Some(PasteRun {
                    pasting,
                    stage: Stage::Checking,
                });
                self.open_paste_alert(found, cx);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use gpui_kit::TestAppContext;
    use zenkai_engine::{Blanks, Engine, Orientation, PasteContent, Workbook};
    use zenkai_types::{CellPos, CellStyle, Range, SheetId, StyleChange};

    use super::{Finished, Written, finished};
    use crate::actions;
    use crate::internal_clip::special::Content;
    use crate::view::harness::Harness;
    use crate::whole_history;

    #[gpui_kit::test]
    fn formulas_of_one_cell_over_many_rows_are_one_formula_and_one_step(cx: &mut TestAppContext) {
        const ROWS: usize = 6_000;
        const SHEET: SheetId = SheetId(0);
        let range = |a1: &str| Range::parse_a1(a1).unwrap();
        let mut book = Workbook::new_empty().unwrap();
        for (cell, text) in [("A1", "4"), ("A6000", "9"), ("B1", "=$A1*2"), ("D1", "old")] {
            book.set_input(SHEET, range(cell).start, text).unwrap();
        }
        book.apply_style(SHEET, range("B1"), StyleChange::Bold(true))
            .unwrap();
        book.apply_style(SHEET, range("D1:D1048576"), StyleChange::Italic(true))
            .unwrap();
        let mut app = Harness::open(cx, book);
        let history = |app: &mut Harness<'_>| {
            app.with_workbook(|book, _| (book.undo_depth(), book.undo_history_bytes()))
        };
        let shown = |app: &mut Harness<'_>| {
            ["D1", "D2", "D6000", "D6001"].map(|a1| {
                app.with_workbook(|book, sheet| {
                    let at = range(a1).start;
                    let cell = book.cell(sheet, at);
                    (book.input(sheet, at), cell.text, cell.style)
                })
            })
        };
        app.select("B1");
        app.dispatch(actions::Copy);
        app.select(&format!("D1:D{ROWS}"));
        let (before, (depth, bytes)) = (shown(&mut app), history(&mut app));

        app.dispatch(actions::PasteSpecial);
        app.update(|workspace, _| {
            let dialog = workspace.paste_special.as_mut().unwrap();
            dialog.state.pick(Content::Formulas);
        });
        app.dispatch(actions::ApplyPasteSpecial);

        let after = shown(&mut app);
        assert_eq!(
            after
                .each_ref()
                .map(|(input, text, _)| (input.as_str(), text.as_str())),
            [
                ("=$A1*2", "8"),
                ("=$A2*2", "0"),
                ("=$A6000*2", "18"),
                ("", "")
            ]
        );
        let styles =
            |cells: &[(String, String, CellStyle); 4]| cells.clone().map(|(_, _, style)| style);
        assert_eq!(
            styles(&after),
            styles(&before),
            "each cell keeps its format"
        );
        let (steps, held) = history(&mut app);
        assert_eq!(steps, depth + 1);
        assert!(
            held - bytes < ROWS,
            "a text for each cell: {} bytes",
            held - bytes
        );

        app.undo();
        assert_eq!(shown(&mut app), before);
        app.dispatch(actions::Redo);
        assert_eq!(shown(&mut app), after);
    }

    #[test]
    fn a_cancel_while_one_formula_is_written_over_many_rows_takes_it_back_whole() {
        const SHEET: SheetId = SheetId(0);
        let range = |a1: &str| Range::parse_a1(a1).unwrap();
        let mut book = Workbook::new_empty().unwrap();
        book.set_input(SHEET, range("B1").start, "=A1*2").unwrap();
        whole_history::fill(&mut book);
        let depth = book.undo_depth();
        let copied = book.copy(SHEET, range("B1")).unwrap();
        let settled = book
            .paste_special(
                SHEET,
                range("D1:D500"),
                &copied,
                PasteContent::Formulas,
                Orientation::AsCopied,
                Blanks::Paste,
            )
            .unwrap();
        assert_eq!(book.input(SHEET, range("D500").start), "=C500*2");
        let done = Written::Done {
            text_left: 0,
            wrote: true,
            settled,
        };
        let ended = finished(&mut book, SHEET, depth, Ok(done), true);
        assert!(matches!(ended, Ok(Finished::Cancelled)));
        for cell in ["D1", "D500"] {
            assert_eq!(book.input(SHEET, range(cell).start), "", "{cell}");
        }
        whole_history::assert_whole(&mut book);
    }

    #[test]
    fn a_cancel_while_the_paste_is_written_keeps_every_older_step() {
        let mut book = Workbook::new_empty().unwrap();
        whole_history::fill(&mut book);
        let depth = book.undo_depth();
        book.set_input(SheetId(0), CellPos::default(), "pasted")
            .unwrap();
        let done = Written::Done {
            text_left: 0,
            wrote: true,
            settled: vec![Range::single(CellPos::default())],
        };
        let seen = book.moves_seen();
        let ended = finished(&mut book, SheetId(0), depth, Ok(done), true);
        assert!(matches!(ended, Ok(Finished::Cancelled)));
        let key = book.sheet_key(SheetId(0)).unwrap();
        let follower = book.follower(seen).unwrap();
        assert!(follower.place(key, CellPos::default()).is_ok());
        whole_history::assert_whole(&mut book);
    }
}

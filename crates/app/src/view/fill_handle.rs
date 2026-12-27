use std::sync::{Arc, Mutex, PoisonError};

use gpui_kit::*;
use zenkai_engine::{
    Engine, EngineError, FillDirection, FillMode, FillOutlook, FilledDown, Workbook,
};
use zenkai_grid::{FillFeedback, FillGesture};
use zenkai_i18n::t;
use zenkai_types::{CellPos, Range, RowIdx, SheetId, WorkbookId};

use super::{Severity, Workspace};
use crate::document::{Document, EditMark};

// Describing the drag reads every cell of the source, so a huge source is not described.
const DESCRIBED_CELLS: u64 = 10_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Outcome {
    Waiting,
    Filled(FilledDown),
    Refused,
    Failed,
}

#[derive(Debug, PartialEq, Eq)]
enum Settled {
    Pending,
    Unchanged,
    Failed,
    Filled {
        last: RowIdx,
        stopped_before: Option<RowIdx>,
    },
}

fn settle(outcome: Outcome, edits_still_queued: bool) -> Settled {
    match outcome {
        Outcome::Filled(FilledDown::Filled {
            last,
            stopped_before,
        }) => Settled::Filled {
            last,
            stopped_before,
        },
        Outcome::Filled(FilledDown::Nothing) | Outcome::Refused => Settled::Unchanged,
        Outcome::Waiting if edits_still_queued => Settled::Pending,
        Outcome::Waiting | Outcome::Failed => Settled::Failed,
    }
}

// A double click that was queued and has not ended. `mark` is the document as it was
// before, for a fill that finds nothing to do.
pub(super) struct FillDownRun {
    document: WorkbookId,
    source: Range,
    outcome: Arc<Mutex<Outcome>>,
    mark: EditMark,
}

#[derive(Default)]
pub(super) struct FillStatus {
    hint: Option<SharedString>,
    // After a double click the result owns the status bar until the pointer leaves the handle.
    held_back: bool,
    described: Option<(Range, FillDirection, Option<FillOutlook>)>,
}

impl FillStatus {
    pub(super) fn hint(&self) -> Option<&SharedString> {
        self.hint.as_ref()
    }
}

fn toggle_key_name() -> &'static str {
    if cfg!(target_os = "macos") {
        "Option"
    } else {
        "Ctrl"
    }
}

fn drag_hint(outlook: Option<FillOutlook>, gesture: FillGesture, key: &str) -> SharedString {
    match (outlook, gesture) {
        (None, _) => t!("status.fill_handle_hint").into(),
        (Some(FillOutlook::CopiesOnly), _) => t!("fill.mode_copy_only").into(),
        (Some(FillOutlook::Series), FillGesture::Plain) => t!("fill.mode_series", key = key).into(),
        (Some(FillOutlook::Copies), FillGesture::Plain) => t!("fill.mode_copy", key = key).into(),
        (Some(FillOutlook::Series), FillGesture::Toggled) => {
            t!("fill.mode_copy_ctrl", key = key).into()
        }
        (Some(FillOutlook::Copies), FillGesture::Toggled) => {
            t!("fill.mode_series_ctrl", key = key).into()
        }
    }
}

// The modifier swaps what a plain drag would do; with nothing to count it changes nothing.
pub(super) fn mode_for(
    workbook: &Workbook,
    sheet: SheetId,
    source: Range,
    direction: Option<FillDirection>,
    gesture: FillGesture,
) -> FillMode {
    match (gesture, direction) {
        (FillGesture::Toggled, Some(direction)) => {
            workbook.fill_outlook(sheet, source, direction).toggled()
        }
        _ => FillMode::Auto,
    }
}

impl Workspace {
    pub(super) fn fill_hint(&self) -> Option<&SharedString> {
        self.fill_status.hint()
    }

    pub(super) fn update_fill_hint(&mut self, cx: &mut Context<Self>) {
        let (hint, counts) = match self.grid.read(cx).fill_feedback() {
            None => {
                self.fill_status = FillStatus::default();
                (None, false)
            }
            Some(FillFeedback::Hover) => {
                let hint = (!self.fill_status.held_back)
                    .then(|| SharedString::from(t!("status.fill_handle_hint")));
                (hint, false)
            }
            Some(FillFeedback::Dragging {
                source,
                target,
                gesture,
            }) => {
                let direction =
                    FillDirection::between(source, target).unwrap_or(FillDirection::Down);
                let outlook = self.described_outlook(source, direction);
                let counts = outlook.is_some_and(|outlook| outlook != FillOutlook::CopiesOnly);
                (Some(drag_hint(outlook, gesture, toggle_key_name())), counts)
            }
        };
        self.fill_status.hint = hint;
        self.grid
            .update(cx, |grid, cx| grid.set_fill_gesture_counts(counts, cx));
        cx.notify();
    }

    fn described_outlook(
        &mut self,
        source: Range,
        direction: FillDirection,
    ) -> Option<FillOutlook> {
        if let Some((cached_source, cached_direction, outlook)) = self.fill_status.described
            && (cached_source, cached_direction) == (source, direction)
        {
            return outlook;
        }
        let outlook = (source.cell_count() <= DESCRIBED_CELLS)
            .then(|| {
                let document = self.documents.active()?;
                let workbook = document.workbook()?;
                Some(workbook.fill_outlook(document.sheet, source, direction))
            })
            .flatten();
        self.fill_status.described = Some((source, direction, outlook));
        outlook
    }

    // The scan for the end of the neighbour's data runs in the same background edit as the
    // fill, because that end can lie far below the rows the grid holds.
    pub(super) fn fill_down_to_data(
        &mut self,
        source: Range,
        gesture: FillGesture,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.fill_run.is_some() {
            return;
        }
        let Some(document) = self.documents.active() else {
            return;
        };
        let (id, sheet, mark) = (document.id, document.sheet, document.edit_mark());
        let outcome = Arc::new(Mutex::new(Outcome::Waiting));
        let left_by_edit = Arc::clone(&outcome);
        let queued = self.edit_on(sheet, window, cx, move |workbook, sheet| {
            let mode = mode_for(workbook, sheet, source, Some(FillDirection::Down), gesture);
            let result = workbook.fill_down_to_data(sheet, source, mode);
            let settled = match &result {
                Ok(filled) => Outcome::Filled(*filled),
                Err(EngineError::FillTooManyCells) => Outcome::Refused,
                Err(_) => Outcome::Failed,
            };
            *left_by_edit.lock().unwrap_or_else(PoisonError::into_inner) = settled;
            result.map(|_| ())
        });
        if !queued {
            return;
        }
        self.fill_run = Some(FillDownRun {
            document: id,
            source,
            outcome,
            mark,
        });
        self.fill_status.held_back = true;
        self.fill_status.hint = None;
        self.busy = Some(t!("busy.filling").into());
        cx.notify();
    }

    // Called when a batch of `id` ends: the fill reports once its own batch has.
    pub(super) fn finish_fill_down(&mut self, id: WorkbookId, cx: &mut Context<Self>) {
        let Some(run) = self.fill_run.as_ref().filter(|run| run.document == id) else {
            return;
        };
        let queued = self.documents.get(id).is_some_and(Document::has_pending);
        let outcome = *run.outcome.lock().unwrap_or_else(PoisonError::into_inner);
        let settled = settle(outcome, queued);
        if settled == Settled::Pending {
            return;
        }
        let Some(run) = self.fill_run.take() else {
            return;
        };
        self.clear_busy(t!("busy.filling"), cx);
        match settled {
            Settled::Pending | Settled::Failed => {}
            Settled::Unchanged => {
                if let Some(document) = self.documents.get_mut(id)
                    && document.forget_unchanged_edit(run.mark)
                {
                    self.retitle = true;
                }
            }
            Settled::Filled {
                last,
                stopped_before,
            } => self.show_fill_down(id, run.source, last, stopped_before, cx),
        }
        cx.notify();
    }

    // The document the fill ran in is gone, or a newer one took its place.
    pub(super) fn abandon_fill_down(&mut self, id: WorkbookId, cx: &mut Context<Self>) {
        if self.fill_run.as_ref().is_some_and(|run| run.document == id) {
            self.fill_run = None;
            self.clear_busy(t!("busy.filling"), cx);
        }
    }

    // The selection grows to the filled rows without scrolling to them, so the view stays
    // where the user was working; the status bar names the last row instead.
    fn show_fill_down(
        &mut self,
        id: WorkbookId,
        source: Range,
        last: RowIdx,
        stopped_before: Option<RowIdx>,
        cx: &mut Context<Self>,
    ) {
        if self.documents.active_id() == Some(id) {
            let end = CellPos::new(last, source.end.col);
            self.grid.update(cx, |grid, cx| {
                if grid.selection().range() == source {
                    grid.select_in_place(source.start, end, cx);
                }
            });
        }
        let row = last.get() + 1;
        let text = match stopped_before {
            None => t!("fill.done_down", row = row),
            Some(next) => t!("fill.done_down_stopped", row = row, next = next.get() + 1),
        };
        self.notify(Severity::Info, text, cx);
    }
}

#[cfg(test)]
mod tests {
    use zenkai_engine::{Engine, FillDirection, FillMode, FillOutlook, FilledDown, Workbook};
    use zenkai_grid::FillGesture;
    use zenkai_types::{CellPos, ColIdx, Range, RowIdx, SheetId};

    use super::{Outcome, Settled, drag_hint, mode_for, settle};

    fn row(index: u32) -> RowIdx {
        RowIdx::clamped(i64::from(index))
    }

    #[test]
    fn a_fill_that_wrote_nothing_leaves_the_document_unchanged() {
        assert_eq!(
            settle(Outcome::Filled(FilledDown::Nothing), false),
            Settled::Unchanged
        );
        assert_eq!(settle(Outcome::Refused, false), Settled::Unchanged);
    }

    #[test]
    fn a_finished_fill_reports_even_when_more_edits_are_queued() {
        let filled = FilledDown::Filled {
            last: row(499),
            stopped_before: Some(row(500)),
        };
        assert_eq!(
            settle(Outcome::Filled(filled), true),
            Settled::Filled {
                last: row(499),
                stopped_before: Some(row(500)),
            }
        );
    }

    #[test]
    fn a_fill_that_has_not_run_waits_while_edits_are_queued() {
        assert_eq!(settle(Outcome::Waiting, true), Settled::Pending);
        assert_eq!(settle(Outcome::Waiting, false), Settled::Failed);
        assert_eq!(settle(Outcome::Failed, true), Settled::Failed);
    }

    #[test]
    fn the_status_names_the_mode_and_what_the_modifier_does() {
        let say = |outlook, gesture| drag_hint(outlook, gesture, "Ctrl").to_string();
        assert_eq!(
            say(Some(FillOutlook::Series), FillGesture::Plain),
            "Fill series. Hold Ctrl to copy cells."
        );
        assert_eq!(
            say(Some(FillOutlook::Series), FillGesture::Toggled),
            "Copy cells. Release Ctrl to fill a series."
        );
        assert_eq!(
            say(Some(FillOutlook::Copies), FillGesture::Plain),
            "Copy cells. Hold Ctrl to fill a series."
        );
        assert_eq!(
            say(Some(FillOutlook::Copies), FillGesture::Toggled),
            "Fill series. Release Ctrl to copy cells."
        );
        assert_eq!(
            say(Some(FillOutlook::CopiesOnly), FillGesture::Toggled),
            "Copy cells."
        );
    }

    #[test]
    fn the_modifier_picks_the_opposite_of_what_a_plain_drag_does() {
        let sheet = SheetId(0);
        let at = |row: i64| CellPos::new(RowIdx::clamped(row), ColIdx::clamped(0));
        let mut book = Workbook::new_empty().unwrap();
        book.set_inputs(
            sheet,
            at(0),
            &[
                vec!["1".to_string()],
                vec!["2".to_string()],
                vec!["x".to_string()],
            ],
        )
        .unwrap();
        let one = Range::single(at(0));
        let two = Range::new(at(0), at(1));
        let text = Range::single(at(2));
        let down = Some(FillDirection::Down);
        let toggled = FillGesture::Toggled;
        assert_eq!(mode_for(&book, sheet, one, down, toggled), FillMode::Series);
        assert_eq!(mode_for(&book, sheet, two, down, toggled), FillMode::Copy);
        assert_eq!(mode_for(&book, sheet, text, down, toggled), FillMode::Copy);
        assert_eq!(
            mode_for(&book, sheet, two, down, FillGesture::Plain),
            FillMode::Auto
        );
        assert_eq!(mode_for(&book, sheet, two, None, toggled), FillMode::Auto);
    }
}

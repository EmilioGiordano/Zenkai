use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use gpui_kit::*;
use zenkai_engine::{Engine, EngineError, Workbook};
use zenkai_i18n::t;
use zenkai_types::{MAX_COLS, MAX_ROWS, Range, Rotation, SheetId, StyleChange, WorkbookId};

use super::areas::{Budget, in_areas_step};
use super::{Severity, Workspace};
use crate::autofit::grow_rows;
use crate::document::EditMark;
use crate::filter::apply::{Ended, JobOutcome};
use crate::job_pill::LongJob;

// Above this many cells a rotation runs in the background with the busy pill;
// rows 1:12 (196,608 cells) and one whole row still run at once.
const BACKGROUND_CELLS: u64 = 200_000;

// A rotation queued and not ended. Cancelling stops the style before it starts, or
// takes the write back when it arrives while writing, with no undo step left.
pub(super) struct RotationJob {
    document: WorkbookId,
    cancel: Arc<AtomicBool>,
    outcome: Arc<JobOutcome>,
    label: SharedString,
    mark: EditMark,
}

// What stops a background rotation from starting. One already running says so; the other
// blockers, a prompt or another long edit, stay silent as they do for every command.
#[derive(Debug, PartialEq, Eq)]
enum Refusal {
    Running,
    Blocked,
}

fn refusal(job_running: bool, blocked: bool) -> Option<Refusal> {
    if job_running {
        Some(Refusal::Running)
    } else if blocked {
        Some(Refusal::Blocked)
    } else {
        None
    }
}

// Choosing the option the active cell already has turns it off, as Excel's Orientation
// menu does; a mixed or unrelated current rotation applies the chosen one.
fn rotation_to_apply(current: Rotation, chosen: Rotation) -> Rotation {
    if current == chosen {
        Rotation::Off
    } else {
        chosen
    }
}

// F4 repeats a rotation only once it is queued, so one that never started cannot repeat.
fn style_to_repeat(
    queued: bool,
    change: StyleChange,
    before: Option<StyleChange>,
) -> Option<StyleChange> {
    if queued { Some(change) } else { before }
}

// Only a rotation that was stopped before it wrote, or took its write back, says so.
fn was_cancelled(ended: Ended) -> bool {
    matches!(ended, Ended::Skipped | Ended::Undone)
}

// The steps of a background rotation: nothing is written once it is cancelled, and a cancel
// that arrives while it writes takes the write back.
fn apply_rotation(
    wb: &mut Workbook,
    sheet: SheetId,
    areas: &[Range],
    change: StyleChange,
    cancelled: impl Fn() -> bool,
) -> Result<Ended, EngineError> {
    if cancelled() {
        return Ok(Ended::Skipped);
    }
    let depth = wb.undo_depth();
    in_areas_step(wb, areas, Budget::Styled, |wb| {
        for range in areas {
            wb.apply_style(sheet, *range, change.clone())?;
        }
        grow_rows(wb, sheet, areas)
    })?;
    if !cancelled() {
        return Ok(Ended::Applied);
    }
    Ok(match wb.take_back_past(depth) {
        Ok(()) => Ended::Undone,
        Err(error) => {
            tracing::warn!(%error, "a canceled rotation could not be taken back");
            Ended::Applied
        }
    })
}

fn runs_in_background(areas: &[Range]) -> bool {
    areas.iter().map(|range| range.cell_count()).sum::<u64>() > BACKGROUND_CELLS
}

fn rotation_label(range: Range) -> SharedString {
    let all_rows = range.rows() == MAX_ROWS;
    let all_cols = range.cols() == MAX_COLS;
    if all_rows && all_cols {
        t!("busy.rotating_sheet").into()
    } else if all_rows {
        let (first, last) = (range.start.col, range.end.col);
        if first == last {
            t!("busy.rotating_column", column = first.letters()).into()
        } else {
            t!(
                "busy.rotating_columns",
                first = first.letters(),
                last = last.letters()
            )
            .into()
        }
    } else if all_cols {
        t!(
            "busy.rotating_rows",
            first = range.start.row,
            last = range.end.row
        )
        .into()
    } else {
        t!("busy.rotating").into()
    }
}

impl Workspace {
    // Every preset applies to the selection in one undo step; F4 repeats it through
    // the last style. A still-calculating workbook reads no active cell.
    pub(super) fn rotate_preset(
        &mut self,
        rotation: Rotation,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.active_sheet().is_none() {
            return;
        }
        let active = self.grid.read(cx).selection().active;
        // While a recalculation holds the workbook the style is unknown.
        let Some(current) = self
            .documents
            .active()
            .and_then(|document| Some((document.workbook()?, document.sheet)))
            .map(|(wb, sheet)| wb.cell(sheet, active).style.rotation)
        else {
            self.notify(Severity::Warning, t!("notice.still_calculating"), cx);
            return;
        };
        let rotation = rotation_to_apply(current, rotation);
        self.rotate(StyleChange::Rotation(rotation), window, cx);
    }

    fn rotate(&mut self, change: StyleChange, window: &mut Window, cx: &mut Context<Self>) {
        let Some(sheet) = self.active_sheet() else {
            return;
        };
        let areas = self.selected_areas(cx);
        if runs_in_background(&areas) {
            self.rotate_in_background(sheet, areas, change, window, cx);
        } else {
            self.style(change, window, cx);
        }
    }

    fn rotate_in_background(
        &mut self,
        sheet: SheetId,
        areas: Vec<Range>,
        change: StyleChange,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // One job at a time across workbooks: the slot holds a single job.
        let blocked = self.prompts.blocks_input() || self.editing_blocked();
        match refusal(self.rotation_job.is_some(), blocked) {
            Some(Refusal::Running) => {
                self.notify(Severity::Info, t!("notice.rotation_running"), cx);
                return;
            }
            Some(Refusal::Blocked) => return,
            None => {}
        }
        if self.refuse_read_only(cx) {
            return;
        }
        let Some(id) = self.documents.active_id() else {
            return;
        };
        let repeat = change.clone();
        self.end_copy_mode(cx);
        let Some((mark, place)) = self
            .documents
            .get(id)
            .map(|document| (document.edit_mark(), document.place_of(sheet)))
        else {
            return;
        };
        let label = match areas.as_slice() {
            [only] => rotation_label(*only),
            _ => t!("busy.rotating").into(),
        };
        let cancel = Arc::new(AtomicBool::new(false));
        let outcome = Arc::new(JobOutcome::default());
        let (job_cancel, job_outcome) = (cancel.clone(), outcome.clone());
        let queued = self.edit_document(id, window, cx, move |wb| {
            let cancelled = || job_cancel.load(Ordering::SeqCst);
            let turned = place
                .now(wb)
                .and_then(|sheet| apply_rotation(wb, sheet, &areas, change, cancelled));
            match turned {
                Ok(ended) => {
                    job_outcome.set(ended);
                    Ok(())
                }
                Err(error) => {
                    job_outcome.set(Ended::Failed);
                    Err(error)
                }
            }
        });
        self.last_style = style_to_repeat(queued, repeat, self.last_style.take());
        if queued {
            self.busy = Some(label.clone());
            self.rotation_job = Some(RotationJob {
                document: id,
                cancel,
                outcome,
                label,
                mark,
            });
            self.start_long_job(LongJob::Rotating, cx);
        }
    }

    pub(super) fn cancel_rotation(&mut self, cx: &mut Context<Self>) {
        if let Some(job) = &mut self.rotation_job {
            job.cancel.store(true, Ordering::SeqCst);
            cx.notify();
        }
    }

    pub(super) fn rotation_is_running(&self) -> bool {
        self.rotation_job
            .as_ref()
            .is_some_and(|job| Some(job.document) == self.documents.active_id())
    }

    // Called when a batch of edits ends: the job's answer is read here, on the UI thread.
    pub(super) fn finish_rotation_job(&mut self, id: WorkbookId, cx: &mut Context<Self>) {
        let Some(job) = self.rotation_job.as_ref().filter(|job| job.document == id) else {
            return;
        };
        if job.outcome.get() == Ended::Pending && self.documents.get(id).is_some() {
            return;
        }
        let Some(job) = self.rotation_job.take() else {
            return;
        };
        self.end_long_job(LongJob::Rotating, cx);
        self.clear_busy(job.label.as_ref(), cx);
        if was_cancelled(job.outcome.get()) {
            if let Some(document) = self.documents.get_mut(id)
                && document.forget_unchanged_edit(job.mark)
            {
                self.retitle = true;
            }
            self.notify(Severity::Info, t!("notice.rotation_cancelled"), cx);
        }
    }

    // The document the rotation ran in is gone, or a newer one took its place.
    pub(super) fn abandon_rotation_job(&mut self, id: WorkbookId, cx: &mut Context<Self>) {
        if self
            .rotation_job
            .as_ref()
            .is_some_and(|job| job.document == id)
        {
            self.rotation_job = None;
            self.end_long_job(LongJob::Rotating, cx);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use zenkai_engine::{Engine, Workbook};
    use zenkai_types::{CellPos, Range, Rotation, SheetId, StyleChange};

    use super::{
        BACKGROUND_CELLS, Refusal, apply_rotation, refusal, rotation_label, rotation_to_apply,
        runs_in_background, style_to_repeat, was_cancelled,
    };
    use crate::filter::apply::Ended;
    use crate::whole_history;

    fn range(text: &str) -> Range {
        Range::parse_a1(text).unwrap()
    }

    #[test]
    fn the_pill_names_what_is_being_rotated() {
        assert_eq!(rotation_label(range("B2:C9")).to_string(), "Rotating text…");
        assert_eq!(
            rotation_label(range("B1:B1048576")).to_string(),
            "Rotating column B…"
        );
        assert_eq!(
            rotation_label(range("B1:D1048576")).to_string(),
            "Rotating columns B to D…"
        );
        assert_eq!(
            rotation_label(range("A1:XFD12")).to_string(),
            "Rotating rows 1 to 12…"
        );
        assert_eq!(
            rotation_label(range("A1:XFD1048576")).to_string(),
            "Rotating the whole sheet…"
        );
    }

    #[test]
    fn a_rotation_leaves_a_cancel_note_only_when_it_was_stopped_or_taken_back() {
        assert!(was_cancelled(Ended::Skipped));
        assert!(was_cancelled(Ended::Undone));
        for ended in [Ended::Applied, Ended::Pending, Ended::Failed] {
            assert!(!was_cancelled(ended), "{ended:?}");
        }
    }

    #[test]
    fn only_a_selection_over_200_000_cells_runs_in_the_background() {
        assert_eq!(BACKGROUND_CELLS, 200_000);
        assert!(!runs_in_background(&[range("A1:A200000")]));
        assert!(runs_in_background(&[range("A1:A200001")]));
        assert!(!runs_in_background(&[range("A1:XFD12")]));
        assert!(runs_in_background(&[range("A1:XFD13")]));
        assert!(runs_in_background(&[range("B1:B1048576")]));
    }

    const SHEET: SheetId = SheetId(0);

    fn at(text: &str) -> CellPos {
        CellPos::parse_a1(text).unwrap()
    }

    fn column_with_text() -> Workbook {
        let mut book = Workbook::new_empty().unwrap();
        book.set_input(SHEET, at("B2"), "text").unwrap();
        book
    }

    fn turn() -> StyleChange {
        StyleChange::Rotation(Rotation::Degrees(45))
    }

    fn whole_column() -> Range {
        range("B1:B1048576")
    }

    fn rotation_of_b2(book: &Workbook) -> Rotation {
        book.cell(SHEET, at("B2")).style.rotation
    }

    #[test]
    fn a_large_selection_rotates_and_undoes_in_one_step() {
        let mut book = column_with_text();
        let ended = apply_rotation(&mut book, SHEET, &[whole_column()], turn(), || false).unwrap();
        assert_eq!(ended, Ended::Applied);
        assert_eq!(rotation_of_b2(&book), Rotation::Degrees(45));
        book.undo().unwrap();
        assert_eq!(rotation_of_b2(&book), Rotation::Off);
        assert_eq!(book.input(SHEET, at("B2")), "text");
    }

    fn row_of_b2(book: &Workbook) -> zenkai_types::LineSize {
        book.row_sizes(SHEET, &[at("B2").row])[0]
    }

    #[test]
    fn a_large_selection_grows_the_rows_of_its_turned_text_and_undo_gives_them_back() {
        let mut book = column_with_text();
        apply_rotation(&mut book, SHEET, &[whole_column()], turn(), || false).unwrap();
        let grown = row_of_b2(&book);
        assert!(grown.pixels > zenkai_types::DEFAULT_ROW_HEIGHT, "{grown:?}");
        assert!(!grown.own, "{grown:?}");
        book.undo().unwrap();
        assert_eq!(rotation_of_b2(&book), Rotation::Off);
        assert!(book.sizes(SHEET).rows.is_empty());
    }

    #[test]
    fn a_cancel_while_the_rotation_writes_takes_the_grown_rows_back_too() {
        let mut book = column_with_text();
        whole_history::fill(&mut book);
        let before = book.sizes(SHEET);
        let checks = Cell::new(0);
        let cancelled_after_the_write = || {
            checks.set(checks.get() + 1);
            checks.get() > 1
        };
        let ended = apply_rotation(
            &mut book,
            SHEET,
            &[whole_column()],
            turn(),
            cancelled_after_the_write,
        )
        .unwrap();
        assert_eq!(ended, Ended::Undone);
        assert_eq!(book.sizes(SHEET), before);
        whole_history::assert_whole(&mut book);
    }

    #[test]
    fn a_rotation_cancelled_before_it_starts_writes_nothing_and_leaves_no_step() {
        let mut book = column_with_text();
        let ended = apply_rotation(&mut book, SHEET, &[whole_column()], turn(), || true).unwrap();
        assert_eq!(ended, Ended::Skipped);
        assert_eq!(rotation_of_b2(&book), Rotation::Off);
        book.undo().unwrap();
        assert_eq!(
            book.input(SHEET, at("B2")),
            "",
            "the next undo is the earlier edit"
        );
    }

    #[test]
    fn a_rotation_cancelled_while_it_writes_is_taken_back_without_an_undo_step() {
        let mut book = column_with_text();
        let checks = Cell::new(0);
        let cancelled_after_the_write = || {
            checks.set(checks.get() + 1);
            checks.get() > 1
        };
        let ended = apply_rotation(
            &mut book,
            SHEET,
            &[whole_column()],
            turn(),
            cancelled_after_the_write,
        )
        .unwrap();
        assert_eq!(ended, Ended::Undone);
        assert_eq!(rotation_of_b2(&book), Rotation::Off);
        book.redo().unwrap();
        assert_eq!(
            rotation_of_b2(&book),
            Rotation::Off,
            "a cancelled rotation cannot be redone"
        );
        book.undo().unwrap();
        assert_eq!(
            book.input(SHEET, at("B2")),
            "",
            "the next undo is the earlier edit"
        );
    }

    #[test]
    fn a_job_already_running_refuses_a_second_rotation_with_a_notice() {
        assert_eq!(refusal(true, false), Some(Refusal::Running));
        assert_eq!(refusal(true, true), Some(Refusal::Running));
        assert_eq!(refusal(false, true), Some(Refusal::Blocked));
        assert_eq!(refusal(false, false), None);
        assert_eq!(
            zenkai_i18n::t!("notice.rotation_running"),
            "A rotation is already running. Wait for it to finish or cancel it first."
        );
    }

    #[test]
    fn choosing_the_checked_option_again_turns_the_rotation_off() {
        for preset in [
            Rotation::Degrees(45),
            Rotation::Degrees(-45),
            Rotation::Degrees(90),
            Rotation::Degrees(-90),
            Rotation::Stacked,
        ] {
            assert_eq!(
                rotation_to_apply(preset, preset),
                Rotation::Off,
                "{preset:?}"
            );
        }
    }

    #[test]
    fn choosing_another_option_applies_it() {
        let chosen = Rotation::Stacked;
        for current in [
            Rotation::Off,
            Rotation::Degrees(45),
            Rotation::Degrees(30),
            Rotation::Kept(200),
        ] {
            assert_eq!(rotation_to_apply(current, chosen), chosen, "{current:?}");
        }
    }

    #[test]
    fn f4_repeats_a_rotation_only_once_it_was_queued() {
        let first = StyleChange::Rotation(Rotation::Degrees(45));
        let second = StyleChange::Rotation(Rotation::Degrees(90));
        assert_eq!(
            style_to_repeat(true, second.clone(), Some(first.clone())),
            Some(second.clone())
        );
        assert_eq!(
            style_to_repeat(false, second, Some(first.clone())),
            Some(first)
        );
        assert_eq!(
            style_to_repeat(false, StyleChange::Rotation(Rotation::Stacked), None),
            None
        );
    }
}

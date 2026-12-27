use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use gpui_kit::*;
use zenkai_engine::{Engine, EngineError, Workbook};
use zenkai_grid::{Selection, spans_all_columns, spans_all_rows};
use zenkai_i18n::t;
use zenkai_types::{
    CellPos, ColIdx, LineAxis, LineChange, MAX_COLS, Range, RowIdx, SheetId, WorkbookId,
};

use super::areas::{Budget, in_areas_step};
use super::{Severity, Workspace};
use crate::document::Document;
use crate::line_size::Lines;

// An insert over several areas runs in the background; the new lines are selected once it
// has run, and only if it did, so a refused insert leaves the selection where it was.
pub(super) struct LinesInserting {
    document: WorkbookId,
    sheet: SheetId,
    areas: Vec<Range>,
    before: Shifted,
    // None for an insert asked while another was in flight.
    shifted: Option<Shifted>,
    inserted: Arc<AtomicBool>,
    depth: Arc<AtomicUsize>,
}

// The insert still on top of the undo stack and the selection it was asked on, so undoing
// it puts that selection back instead of leaving the shifted one.
pub(super) struct InsertedLines {
    document: WorkbookId,
    sheet: SheetId,
    depth: usize,
    before: Shifted,
    after: Vec<Range>,
}

pub(super) struct UndoingInsert {
    document: WorkbookId,
    before: Shifted,
    after: Vec<Range>,
    pub(super) undone: Arc<AtomicBool>,
}

// The selection after the insert: the active area keeps its active cell and its drag direction.
#[derive(Clone)]
struct Shifted {
    selection: Selection,
    rest: Vec<Range>,
}

fn shifted_selection(selection: Selection, areas: &[Range], shifted: &[Range]) -> Option<Shifted> {
    let (from, to) = (areas.first()?, shifted.first()?);
    let rows = i64::from(to.start.row.get()) - i64::from(from.start.row.get());
    let cols = i64::from(to.start.col.get()) - i64::from(from.start.col.get());
    let moved = |at: CellPos| CellPos::new(at.row.offset(rows), at.col.offset(cols));
    Some(Shifted {
        selection: Selection {
            active: moved(selection.active),
            corner: moved(selection.corner),
        },
        rest: shifted[1..].to_vec(),
    })
}

pub(super) fn whole_lines_axis(areas: &[Range]) -> Option<LineAxis> {
    let axis_of = |area: &Range| match (spans_all_rows(area), spans_all_columns(area)) {
        (false, true) => Some(LineAxis::Row),
        (true, false) => Some(LineAxis::Column),
        _ => None,
    };
    let first = axis_of(areas.first()?)?;
    areas
        .iter()
        .all(|area| axis_of(area) == Some(first))
        .then_some(first)
}

// Several whole rows or whole columns to copy as one clip: touching and overlapping areas
// are merged first, so each line is copied once. `hull` is the one rectangle around them.
pub(super) struct LinesCopy {
    pub(super) axis: LineAxis,
    pub(super) runs: Vec<Lines>,
    pub(super) hull: Range,
}

pub(super) fn copyable_lines(areas: &[Range]) -> Option<LinesCopy> {
    if areas.len() < 2 {
        return None;
    }
    let axis = whole_lines_axis(areas)?;
    let runs = Lines::union_of(axis, areas);
    let hull = Range::new(runs.first()?.range().start, runs.last()?.range().end);
    Some(LinesCopy { axis, runs, hull })
}

// Runs go from the last to the first, so the positions of the earlier ones still hold.
fn apply_runs(
    workbook: &mut Workbook,
    sheet: SheetId,
    axis: LineAxis,
    runs: &[Lines],
    change: LineChange,
) -> Result<(), EngineError> {
    let row = |run: &Lines| RowIdx::clamped(i64::from(run.first));
    let columns = |run: &Lines| {
        let first = ColIdx::clamped(i64::from(run.first));
        (first, u16::try_from(run.count()).unwrap_or(MAX_COLS))
    };
    let mut last_first = runs.iter().rev();
    match (axis, change) {
        (LineAxis::Row, LineChange::Insert) => {
            last_first.try_for_each(|run| workbook.insert_rows(sheet, row(run), run.count()))
        }
        (LineAxis::Row, LineChange::Delete) => {
            last_first.try_for_each(|run| workbook.delete_rows(sheet, row(run), run.count()))
        }
        (LineAxis::Column, LineChange::Insert) => last_first.try_for_each(|run| {
            let (first, count) = columns(run);
            workbook.insert_columns(sheet, first, count)
        }),
        (LineAxis::Column, LineChange::Delete) => {
            let runs: Vec<_> = runs.iter().map(columns).collect();
            workbook.delete_column_runs(sheet, &runs)
        }
    }
}

// What stays selected after an insert: the new blank lines, so an area moves down or right
// by the lines inserted before its own run.
pub(super) fn after_insert(axis: LineAxis, runs: &[Lines], areas: &[Range]) -> Vec<Range> {
    areas
        .iter()
        .map(|area| {
            let first = Lines::of(axis, *area).first;
            let inserted: u32 = runs
                .iter()
                .take_while(|run| run.last < first)
                .map(|run| run.count())
                .sum();
            let by = i64::from(inserted);
            match axis {
                LineAxis::Row => Range::new(
                    CellPos::new(area.start.row.offset(by), area.start.col),
                    CellPos::new(area.end.row.offset(by), area.end.col),
                ),
                LineAxis::Column => Range::new(
                    CellPos::new(area.start.row, area.start.col.offset(by)),
                    CellPos::new(area.end.row, area.end.col.offset(by)),
                ),
            }
        })
        .collect()
}

impl Workspace {
    // Insert and Delete on several areas: only whole rows or only whole columns of the axis
    // asked for, and every merged run is done in one undo step.
    pub(super) fn edit_lines_of_areas(
        &mut self,
        axis: LineAxis,
        change: LineChange,
        areas: Vec<Range>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // The whole sheet among the areas would take every line, which no insert or delete can.
        if areas
            .iter()
            .any(|area| spans_all_rows(area) && spans_all_columns(area))
        {
            self.notify(Severity::Warning, t!("notice.select_rows_or_columns"), cx);
            return;
        }
        match whole_lines_axis(&areas) {
            None => {
                self.refuse_several_areas(cx);
                return;
            }
            Some(found) if found != axis => {
                self.notify(Severity::Warning, t!("notice.select_rows_or_columns"), cx);
                return;
            }
            Some(_) => {}
        }
        let runs = Lines::union_of(axis, &areas);
        if runs.iter().any(|run| run.is_all()) {
            self.notify(Severity::Warning, t!("notice.select_rows_or_columns"), cx);
            return;
        }
        let Some(sheet) = self.active_sheet() else {
            return;
        };
        let Some(document) = self.documents.active().map(|document| document.id) else {
            return;
        };
        let selection = self.grid.read(cx).selection();
        let inserted = Arc::new(AtomicBool::new(false));
        let ran = Arc::clone(&inserted);
        let depth = Arc::new(AtomicUsize::new(0));
        let reached = Arc::clone(&depth);
        let (edit_runs, edit_areas) = (runs.clone(), areas.clone());
        let queued = self.edit_on(sheet, window, cx, move |wb, sheet| {
            if change == LineChange::Insert {
                let inserts: Vec<_> = edit_runs
                    .iter()
                    .map(|run| (run.first, run.count()))
                    .collect();
                wb.check_inserts(sheet, axis, &inserts)?;
            }
            in_areas_step(wb, &edit_areas, Budget::Unlimited, |wb| {
                apply_runs(wb, sheet, axis, &edit_runs, change)
            })?;
            reached.store(wb.undo_depth(), Ordering::Release);
            ran.store(true, Ordering::Release);
            Ok(())
        });
        if !queued || change != LineChange::Insert {
            return;
        }
        // Inserts in flight together shift the lines several times, so none moves the selection.
        // The newest keeps the slot: one asked before it ends must still find it.
        let shifted = match self.lines_inserting.take() {
            Some(_) => None,
            None => shifted_selection(selection, &areas, &after_insert(axis, &runs, &areas)),
        };
        let before = Shifted {
            selection,
            rest: areas[1..].to_vec(),
        };
        self.lines_inserting = Some(LinesInserting {
            document,
            sheet,
            before,
            shifted,
            areas,
            inserted,
            depth,
        });
    }

    // Called when a batch of `id` ends. The selection moves only while it is still the one
    // the insert was asked on.
    pub(super) fn finish_lines_inserting(&mut self, id: WorkbookId, cx: &mut Context<Self>) {
        let Some(pending) = self
            .lines_inserting
            .take_if(|pending| pending.document == id)
        else {
            return;
        };
        if !pending.inserted.load(Ordering::Acquire) {
            if self.documents.get(id).is_some_and(Document::has_pending) {
                self.lines_inserting = Some(pending);
            }
            return;
        }
        let Some(shifted) = pending.shifted else {
            return;
        };
        let on_screen = self
            .documents
            .active()
            .is_some_and(|document| document.id == id && document.sheet == pending.sheet);
        if on_screen && self.selected_areas(cx) == pending.areas {
            self.grid.update(cx, |grid, cx| {
                grid.select_ranges_from(shifted.selection, &shifted.rest, cx)
            });
            let mut after = vec![Range::new(
                shifted.selection.active,
                shifted.selection.corner,
            )];
            after.extend(shifted.rest.iter().copied());
            self.inserted_lines = Some(InsertedLines {
                document: id,
                sheet: pending.sheet,
                depth: pending.depth.load(Ordering::Acquire),
                before: pending.before,
                after,
            });
        }
    }

    // Read before an undo is queued, kept only once it is: only an undo of the very insert
    // that moved the selection gives it back.
    pub(super) fn prepare_undoing_insert(&self, cx: &App) -> Option<UndoingInsert> {
        let inserted = self.inserted_lines.as_ref()?;
        let document = self.documents.active()?;
        let on_top = document.id == inserted.document
            && document.sheet == inserted.sheet
            && document
                .workbook()
                .is_some_and(|workbook| workbook.undo_depth() == inserted.depth);
        (on_top && self.selected_areas(cx) == inserted.after).then(|| UndoingInsert {
            document: inserted.document,
            before: inserted.before.clone(),
            after: inserted.after.clone(),
            undone: Arc::new(AtomicBool::new(false)),
        })
    }

    pub(super) fn finish_insert_undo(&mut self, id: WorkbookId, cx: &mut Context<Self>) {
        let Some(undoing) = self
            .undoing_insert
            .take_if(|undoing| undoing.document == id)
        else {
            return;
        };
        if undoing.undone.load(Ordering::Acquire) && self.selected_areas(cx) == undoing.after {
            self.grid.update(cx, |grid, cx| {
                grid.select_ranges_from(undoing.before.selection, &undoing.before.rest, cx)
            });
        }
    }

    pub(super) fn abandon_lines_inserting(&mut self, id: WorkbookId) {
        if self
            .lines_inserting
            .as_ref()
            .is_some_and(|pending| pending.document == id)
        {
            self.lines_inserting = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use zenkai_types::{LineAxis, Range};

    use super::{after_insert, whole_lines_axis};
    use crate::line_size::Lines;

    fn areas(texts: &[&str]) -> Vec<Range> {
        texts
            .iter()
            .map(|text| Range::parse_a1(text).unwrap())
            .collect()
    }

    #[test]
    fn only_areas_that_all_span_the_same_whole_lines_have_an_axis() {
        let columns = areas(&["B1:C1048576", "F1:F1048576"]);
        assert_eq!(whole_lines_axis(&columns), Some(LineAxis::Column));
        let rows = areas(&["A2:XFD3", "A6:XFD6"]);
        assert_eq!(whole_lines_axis(&rows), Some(LineAxis::Row));
        assert_eq!(
            whole_lines_axis(&areas(&["B1:C1048576", "A2:XFD3"])),
            None,
            "a column with a row"
        );
        assert_eq!(whole_lines_axis(&areas(&["A1:B2", "D1:E2"])), None);
        assert_eq!(whole_lines_axis(&areas(&["A1:XFD1048576"])), None);
        assert_eq!(whole_lines_axis(&[]), None);
    }

    #[test]
    fn an_insert_moves_each_area_by_the_lines_inserted_before_its_run() {
        let columns = areas(&["B1:C1048576", "F1:F1048576"]);
        let runs = Lines::union_of(LineAxis::Column, &columns);
        assert_eq!(
            after_insert(LineAxis::Column, &runs, &columns),
            areas(&["B1:C1048576", "H1:H1048576"])
        );
        let rows = areas(&["A2:XFD3", "A6:XFD6"]);
        let runs = Lines::union_of(LineAxis::Row, &rows);
        assert_eq!(
            after_insert(LineAxis::Row, &runs, &rows),
            areas(&["A2:XFD3", "A8:XFD8"])
        );
    }

    #[test]
    fn areas_in_the_same_merged_run_stay_where_they_are() {
        let columns = areas(&["C1:D1048576", "B1:C1048576", "G1:G1048576"]);
        let runs = Lines::union_of(LineAxis::Column, &columns);
        assert_eq!(
            after_insert(LineAxis::Column, &runs, &columns),
            areas(&["C1:D1048576", "B1:C1048576", "J1:J1048576"])
        );
    }
}

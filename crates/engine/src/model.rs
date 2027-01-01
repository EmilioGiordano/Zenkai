use std::collections::{HashMap, VecDeque};
use std::ops::{ControlFlow, Deref, DerefMut};
use std::sync::{Mutex, MutexGuard, PoisonError};

use ironcalc::base::cell_store::CellStore;
use ironcalc::base::expressions::types::Area;
use ironcalc::base::types::{Cell, Worksheet};
use ironcalc::base::{Model, StepCells, UserModel};
use zenkai_types::{
    CellPos, ColIdx, ContentSpan, LoggedChange, Range, RowIdx, SheetChange, SheetId,
};

use crate::cell_moves::{LoggedMove, MAX_LOGGED_AREAS};
use crate::error::EngineError;
use crate::undo_limit::UNDO_HISTORY_BYTES;
use crate::workbook::{col_i32, row_i32};

// IronCalc computes a sheet's dimension by walking every cell, which on a large sheet
// is too slow to repeat on every scroll or keystroke. Any mutable access to the model
// goes through `deref_mut`, which drops the cached ends, so they can never go stale;
// only the methods below that know an edit's reach keep them.
pub struct CachedModel {
    model: UserModel<'static>,
    extents: Mutex<HashMap<SheetId, Extent>>,
    line_styles: Mutex<HashMap<SheetId, bool>>,
    hidden_rows: Mutex<HashMap<SheetId, Vec<i32>>>,
    format_edits: FormatEdits,
    log: ChangeLog<LoggedChange>,
    moves: ChangeLog<LoggedMove>,
}

// Changes are numbered from one and the oldest are dropped first.
const MAX_LOGGED_CHANGES: usize = 1024;

struct ChangeLog<T> {
    kept: VecDeque<T>,
    last: u64,
}

impl<T> Default for ChangeLog<T> {
    fn default() -> ChangeLog<T> {
        ChangeLog {
            kept: VecDeque::new(),
            last: 0,
        }
    }
}

impl<T: Clone> ChangeLog<T> {
    fn push(&mut self, change: T) {
        self.last += 1;
        self.kept.push_back(change);
        if self.kept.len() > MAX_LOGGED_CHANGES {
            self.kept.pop_front();
        }
    }

    fn forget_after(&mut self, seen: u64) {
        while self.last > seen && self.kept.pop_back().is_some() {
            self.last -= 1;
        }
    }

    fn since(&self, seen: u64) -> Option<Vec<T>> {
        if seen > self.last {
            return None;
        }
        let oldest = self.last + 1 - u64::try_from(self.kept.len()).ok()?;
        if seen + 1 < oldest {
            return None;
        }
        let skip = usize::try_from(seen + 1 - oldest).unwrap_or(usize::MAX);
        Some(self.kept.iter().skip(skip).cloned().collect())
    }
}

// Commands that may change what a CSV cannot hold, counted since the workbook was built or
// woken. Undo takes none back, so a count above zero means something may have changed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FormatEdits {
    pub numbers: u64,
    pub other: u64,
    // Cells rearranged in a way the changes logged do not describe.
    pub moved: u64,
    pub seq: u64,
}

#[derive(Clone, Copy)]
struct Extent {
    // `None` for a sheet without cells, which reads as ending at A1.
    last: Option<CellPos>,
    // A dynamic array formula spills on evaluation, adding or removing cells wherever its
    // result reaches, even after an edit on another sheet. IronCalc stores a formula that
    // may return an array as a dynamic anchor as soon as it is entered, so a sheet only
    // gains one where a cell is written. One known to give a single value does not count.
    spills: bool,
}

#[derive(Clone, Copy, Debug)]
pub(crate) enum HistoryStep {
    Undo,
    Redo,
}

// An undo or redo taken and not evaluated yet. `reach` is what it may have changed, or `None`
// when that may be anything.
#[must_use]
pub(crate) struct TakenStep {
    reach: Option<StepCells>,
    evaluations: u64,
    was_paused: bool,
}

// What an edit may do to the cells inside the areas it reports.
#[derive(Clone, Copy)]
enum CellChange {
    AddOnly,
    AddOrRemove,
    // Every cell exists and none may spill.
    Filled,
}

pub(crate) fn position(row: i32, col: i32) -> CellPos {
    CellPos::new(
        RowIdx::clamped(i64::from(row) - 1),
        ColIdx::clamped(i64::from(col) - 1),
    )
}

fn step_area(area: &Area) -> Option<(SheetId, Range)> {
    if area.width < 1 || area.height < 1 {
        return None;
    }
    let end = position(
        area.row.saturating_add(area.height - 1),
        area.column.saturating_add(area.width - 1),
    );
    Some((
        SheetId(area.sheet),
        Range::new(position(area.row, area.column), end),
    ))
}

// Matches IronCalc's `Worksheet::dimension`: rows without cells still count, but a sheet
// without any cell ends at A1.
fn extent_of(model: &Model<'_>, sheet: SheetId, worksheet: &Worksheet) -> Extent {
    let cells = &worksheet.sheet_data;
    let last_col = cells.column_bounds().map(|(_, last)| last);
    Extent {
        last: cells
            .last_row()
            .zip(last_col)
            .map(|(row, col)| position(row, col)),
        // A dynamic array is a formula, and a sheet that never held one stores none.
        spills: !worksheet.shared_formulas.is_empty()
            && cells
                .iter()
                .any(|(_, _, cell)| model.may_spill(sheet.0, cell)),
    }
}

// Visits the cells of `sheet_data` inside `area`, walking whichever side is smaller, until
// `visit` breaks. `ordered` walks the cells of each row in order, which costs a sort of what is
// in the way; the rows come in order either way.
pub(crate) fn walk_within(
    sheet_data: &CellStore,
    area: Range,
    ordered: bool,
    mut visit: impl FnMut(i32, i32, &Cell) -> ControlFlow<()>,
) {
    let rows = row_i32(area.start.row)..=row_i32(area.end.row);
    let cols = col_i32(area.start.col)..=col_i32(area.end.col);
    let mut in_row = |row: i32| -> ControlFlow<()> {
        if usize::from(area.cols()) < sheet_data.row_len(row) {
            for col in cols.clone() {
                if let Some(cell) = sheet_data.get(row, col) {
                    visit(row, col, cell)?;
                }
            }
        } else if ordered {
            let mut cells: Vec<(i32, &Cell)> = sheet_data
                .row_cells(row)
                .filter(|(col, _)| cols.contains(col))
                .collect();
            cells.sort_unstable_by_key(|(col, _)| *col);
            for (col, cell) in cells {
                visit(row, col, cell)?;
            }
        } else {
            for (col, cell) in sheet_data
                .row_cells(row)
                .filter(|(col, _)| cols.contains(col))
            {
                visit(row, col, cell)?;
            }
        }
        ControlFlow::Continue(())
    };
    if usize::try_from(area.rows()).is_ok_and(|rows| rows < sheet_data.row_count()) {
        for row in rows {
            if in_row(row).is_break() {
                return;
            }
        }
    } else {
        for row in sheet_data.rows().filter(|row| rows.contains(row)) {
            if in_row(row).is_break() {
                return;
            }
        }
    }
}

// Visits the cells of `sheet_data` inside `area`, in no particular order.
pub(crate) fn for_each_within(
    sheet_data: &CellStore,
    area: Range,
    mut visit: impl FnMut(i32, i32, &Cell),
) {
    walk_within(sheet_data, area, false, |row, col, cell| {
        visit(row, col, cell);
        ControlFlow::Continue(())
    });
}

// Stops at the first cell with contents, which an empty text and a spilled one are too.
pub(crate) fn any_content_within(sheet_data: &CellStore, area: Range) -> bool {
    let mut found = false;
    walk_within(sheet_data, area, false, |_, _, cell| {
        found = !matches!(cell, Cell::EmptyCell { .. });
        if found {
            ControlFlow::Break(())
        } else {
            ControlFlow::Continue(())
        }
    });
    found
}

// Cells holding contents (not just a style) inside `area`, in no particular order.
pub(crate) fn content_cells_within(sheet_data: &CellStore, area: Range) -> Vec<CellPos> {
    let mut cells = Vec::new();
    for_each_within(sheet_data, area, |row, col, cell| {
        if !matches!(cell, Cell::EmptyCell { .. }) {
            cells.push(position(row, col));
        }
    });
    cells
}

impl CachedModel {
    pub fn new(mut model: UserModel<'static>) -> CachedModel {
        // No other model is kept in sync with this one, and the queue would hold every undo
        // step a second time for the life of the workbook.
        model.disable_send_queue();
        // A woken workbook comes with its history, and only an edit drops steps.
        model.limit_next_edits(UNDO_HISTORY_BYTES);
        CachedModel {
            model,
            extents: Mutex::new(HashMap::new()),
            line_styles: Mutex::new(HashMap::new()),
            hidden_rows: Mutex::new(HashMap::new()),
            format_edits: FormatEdits::default(),
            log: ChangeLog::default(),
            moves: ChangeLog::default(),
        }
    }

    pub fn format_edits(&self) -> FormatEdits {
        FormatEdits {
            seq: self.log.last,
            ..self.format_edits
        }
    }

    // Called once a workbook is built with commands that log: only what comes after matters.
    pub fn forget_changes(&mut self) {
        self.format_edits = FormatEdits::default();
        self.log = ChangeLog::default();
    }

    pub(crate) fn record_change(&mut self, sheet: u32, change: SheetChange) {
        self.log.push(LoggedChange { sheet, change });
    }

    pub(crate) fn record_unknown(&mut self) {
        self.record_change(0, SheetChange::Unknown);
        self.format_edits.moved += 1;
    }

    pub fn changes_since(&self, seen: u64) -> Option<Vec<LoggedChange>> {
        self.log.since(seen)
    }

    pub(crate) fn record_move(&mut self, moved: LoggedMove) {
        self.moves.push(moved);
        let mut areas: usize = self.moves.kept.iter().map(LoggedMove::areas).sum();
        // The newest stays whatever its size: nothing has followed it yet.
        while areas > MAX_LOGGED_AREAS && self.moves.kept.len() > 1 {
            let dropped = self.moves.kept.pop_front();
            areas -= dropped.map_or(0, |oldest| oldest.areas());
        }
    }

    // For a step taken back whole, which leaves every cell where it was.
    pub(crate) fn forget_moves_after(&mut self, seen: u64) {
        self.moves.forget_after(seen);
    }

    pub(crate) fn moves_seen(&self) -> u64 {
        self.moves.last
    }

    pub(crate) fn moves_since(&self, seen: u64) -> Option<Vec<LoggedMove>> {
        self.moves.since(seen)
    }

    pub(crate) fn sheet_key(&self, index: u32) -> Option<u32> {
        let worksheets = &self.model.get_model().workbook.worksheets;
        worksheets
            .get(usize::try_from(index).ok()?)
            .map(|ws| ws.sheet_id)
    }

    // Sorted, unique 1-based hidden row numbers read by IronCalc's first-entry rule.
    pub(crate) fn with_hidden_rows<T>(
        &self,
        sheet: SheetId,
        read: impl FnOnce(&[i32]) -> T,
    ) -> Result<T, EngineError> {
        let mut cache = self
            .hidden_rows
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if let Some(rows) = cache.get(&sheet) {
            return Ok(read(rows));
        }
        let hidden = {
            let _span = tracing::info_span!("hidden_rows_index").entered();
            let ws = self
                .model
                .get_model()
                .workbook
                .worksheet(sheet.0)
                .map_err(|_| EngineError::UnknownSheet(sheet))?;
            ws.hidden_rows()
        };
        let answer = read(&hidden);
        cache.insert(sheet, hidden);
        Ok(answer)
    }

    pub(crate) fn invalidate_hidden_rows(&mut self, sheet: SheetId) {
        self.hidden_rows
            .get_mut()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(&sheet);
    }

    #[cfg(test)]
    pub(crate) fn has_cached_hidden_rows(&self, sheet: SheetId) -> bool {
        self.hidden_rows
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .contains_key(&sheet)
    }

    // Whether any row or column of the sheet has a style of its own, which copying cells
    // carries along; read once until a style changes.
    pub(crate) fn sheet_has_line_styles(&self, sheet: SheetId) -> bool {
        let mut known = self
            .line_styles
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        *known.entry(sheet).or_insert_with(|| {
            match self.model.get_model().workbook.worksheet(sheet.0) {
                Ok(ws) => {
                    ws.rows.iter().any(|row| row.custom_format && row.s != 0)
                        || ws.cols.iter().any(|col| col.style.is_some_and(|s| s != 0))
                }
                Err(_) => true,
            }
        })
    }

    pub(crate) fn count_number_format_edit(&mut self) {
        self.format_edits.numbers += 1;
        self.line_styles
            .get_mut()
            .unwrap_or_else(PoisonError::into_inner)
            .clear();
    }

    pub(crate) fn count_style_edit(&mut self) {
        self.format_edits.other += 1;
        self.line_styles
            .get_mut()
            .unwrap_or_else(PoisonError::into_inner)
            .clear();
    }

    pub(crate) fn count_moved_edit(&mut self) {
        self.format_edits.moved += 1;
    }

    pub(crate) fn set_format_edits(&mut self, edits: FormatEdits) {
        self.format_edits = edits;
    }

    // Commands that carry the style of cells along with their content.
    pub(crate) fn count_copy_edit(&mut self) {
        self.format_edits.numbers += 1;
        self.format_edits.other += 1;
    }

    // The cache only holds derived values, so a lock poisoned by a panicked reader
    // still holds valid entries.
    fn cache(&self) -> MutexGuard<'_, HashMap<SheetId, Extent>> {
        self.extents.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn cache_mut(&mut self) -> &mut HashMap<SheetId, Extent> {
        self.extents
            .get_mut()
            .unwrap_or_else(PoisonError::into_inner)
    }

    // `None` when `used_end` would have to walk the whole sheet.
    pub fn used_end_if_known(&self, sheet: SheetId) -> Option<CellPos> {
        let extent = self.cache().get(&sheet).copied()?;
        Some(extent.last.unwrap_or_default())
    }

    pub fn used_end(&self, sheet: SheetId) -> CellPos {
        if let Some(extent) = self.cache().get(&sheet) {
            return extent.last.unwrap_or_default();
        }
        let extent = match self.model.get_model().workbook.worksheet(sheet.0) {
            Ok(ws) => extent_of(self.model.get_model(), sheet, ws),
            Err(error) => {
                tracing::warn!(sheet = sheet.0, %error, "could not read the sheet dimension");
                return CellPos::default();
            }
        };
        self.cache().insert(sheet, extent);
        extent.last.unwrap_or_default()
    }

    // For edits that write only inside `area` of `sheet` and remove no cell but the spill of
    // a dynamic array anchored there, such as typing or styling a range. The cached end
    // grows to the cells now there instead of walking the sheet again.
    pub(crate) fn write_within<T>(
        &mut self,
        sheet: SheetId,
        area: Range,
        edit: impl FnOnce(&mut UserModel<'static>) -> T,
    ) -> T {
        let evaluations = self.full_evaluations();
        let rewalk = self.spill_anchored_in(sheet, area);
        let result = edit(&mut self.model);
        self.keep_extents(
            &[(sheet, area)],
            CellChange::AddOnly,
            rewalk.as_slice(),
            evaluations,
        );
        result
    }

    // `write_within` for an edit that, when it gives true, left in every cell of `area` a
    // formula that cannot spill, so the end follows from the area and no cell is read.
    pub(crate) fn fill_within(
        &mut self,
        sheet: SheetId,
        area: Range,
        edit: impl FnOnce(&mut UserModel<'static>) -> Result<bool, String>,
    ) -> Result<bool, String> {
        let evaluations = self.full_evaluations();
        let rewalk = self.spill_anchored_in(sheet, area);
        let result = edit(&mut self.model);
        let change = match result {
            Ok(true) => CellChange::Filled,
            Ok(false) | Err(_) => CellChange::AddOnly,
        };
        self.keep_extents(&[(sheet, area)], change, rewalk.as_slice(), evaluations);
        result
    }

    // `write_within` for the cells of `cells` alone, wherever they are.
    pub(crate) fn write_cells<T>(
        &mut self,
        sheet: SheetId,
        cells: &[CellPos],
        edit: impl FnOnce(&mut UserModel<'static>) -> T,
    ) -> T {
        let evaluations = self.full_evaluations();
        let rewalk = cells
            .iter()
            .find_map(|pos| self.spill_anchored_in(sheet, Range::single(*pos)));
        let result = edit(&mut self.model);
        let changed: Vec<(SheetId, Range)> = cells
            .iter()
            .map(|pos| (sheet, Range::single(*pos)))
            .collect();
        self.keep_extents(
            &changed,
            CellChange::AddOnly,
            rewalk.as_slice(),
            evaluations,
        );
        result
    }

    // For clearing contents inside `area` of `sheet`: a cleared cell stays as an empty one,
    // so no cell goes but the spill of a dynamic array anchored there.
    pub(crate) fn clear_within<T>(
        &mut self,
        sheet: SheetId,
        area: Range,
        edit: impl FnOnce(&mut UserModel<'static>) -> T,
    ) -> T {
        let evaluations = self.full_evaluations();
        let rewalk = self.spill_anchored_in(sheet, area);
        let result = edit(&mut self.model);
        self.keep_extents(&[], CellChange::AddOnly, rewalk.as_slice(), evaluations);
        result
    }

    // For edits that may add or remove cells only inside `area` of `sheet`: removing duplicate
    // rows empties the rows freed at the bottom of the area, and painting a format removes
    // the cells it leaves without a style.
    pub(crate) fn write_removing_within<T>(
        &mut self,
        sheet: SheetId,
        area: Range,
        edit: impl FnOnce(&mut UserModel<'static>) -> T,
    ) -> T {
        let evaluations = self.full_evaluations();
        let result = edit(&mut self.model);
        self.keep_extents(&[(sheet, area)], CellChange::AddOrRemove, &[], evaluations);
        result
    }

    // For edits that add or remove no cell themselves: row and column sizes, hidden lines,
    // frozen panes, opening or closing an edit group.
    pub(crate) fn edit_keeping_cells<T>(
        &mut self,
        edit: impl FnOnce(&mut UserModel<'static>) -> T,
    ) -> T {
        let evaluations = self.full_evaluations();
        let result = edit(&mut self.model);
        self.keep_extents(&[], CellChange::AddOnly, &[], evaluations);
        result
    }

    // What is kept outside the model for its next undo or redo; no cell depends on it.
    pub(crate) fn weigh_step(&mut self, step: HistoryStep, bytes: usize) {
        match step {
            HistoryStep::Undo => self.model.weigh_undo_step(bytes),
            HistoryStep::Redo => self.model.weigh_redo_step(bytes),
        }
    }

    pub(crate) fn free_dropped_steps(&mut self) {
        self.model.free_dropped_steps();
    }

    // Takes the next undo or redo and leaves evaluating it to `finish_step`, which must follow
    // also when it fails, so the caller can put the tables of the parser in place in between.
    // The cells it changes are read before it is taken.
    pub(crate) fn take_step(&mut self, step: HistoryStep) -> (TakenStep, Result<(), String>) {
        let evaluations = self.full_evaluations();
        let was_paused = self.model.is_evaluation_paused();
        self.model.pause_evaluation();
        let (reach, result) = match step {
            HistoryStep::Undo => (self.model.undo_cells(), self.model.undo()),
            HistoryStep::Redo => (self.model.redo_cells(), self.model.redo()),
        };
        self.line_styles
            .get_mut()
            .unwrap_or_else(PoisonError::into_inner)
            .clear();
        self.hidden_rows
            .get_mut()
            .unwrap_or_else(PoisonError::into_inner)
            .clear();
        let taken = TakenStep {
            // A step that failed may have applied in part.
            reach: reach.filter(|_| result.is_ok()),
            evaluations,
            was_paused,
        };
        (taken, result)
    }

    pub(crate) fn finish_step(&mut self, taken: TakenStep) -> bool {
        let mut evaluated = false;
        if !taken.was_paused {
            self.model.resume_evaluation();
            evaluated = self.model.evaluate_if_left_out();
        }
        match taken.reach {
            Some(StepCells {
                areas,
                sheets,
                content,
            }) => {
                let changed: Vec<(SheetId, Range)> = areas.iter().filter_map(step_area).collect();
                let rebuilt: Vec<SheetId> = sheets.iter().copied().map(SheetId).collect();
                self.keep_extents(
                    &changed,
                    CellChange::AddOrRemove,
                    &rebuilt,
                    taken.evaluations,
                );
                for (sheet, range) in content.iter().filter_map(step_area) {
                    match self.sheet_key(sheet.0) {
                        Some(key) => {
                            self.record_change(key, SheetChange::Content(ContentSpan::of(range)))
                        }
                        None => self.record_unknown(),
                    }
                }
                if !sheets.is_empty() {
                    self.record_unknown();
                }
            }
            None => {
                self.cache_mut().clear();
                self.record_unknown();
            }
        }
        evaluated
    }

    fn full_evaluations(&self) -> u64 {
        self.model.get_model().full_evaluations()
    }

    // Evaluation adds or removes cells only on sheets holding a dynamic array, and only in
    // a full evaluation: an incremental one falls back to a full one whenever a spill
    // could grow, shrink or move. An edit that evaluated nothing in full, `evaluations`
    // being the count before it, left spills alone; no edit may leave evaluation paused.
    // After a full one every sheet holding a dynamic array that may spill is walked again,
    // including one the edit just gave its first or one that spilled unannounced. Every other
    // sheet keeps its end unless the edit changed cells of it or it is in `rewalk`, as one
    // whose rows or columns it moved.
    fn keep_extents(
        &mut self,
        changed: &[(SheetId, Range)],
        change: CellChange,
        rewalk: &[SheetId],
        evaluations: u64,
    ) {
        let spills_unchanged = self.full_evaluations() == evaluations;
        let cached = std::mem::take(self.cache_mut());
        let kept: HashMap<SheetId, Extent> = cached
            .into_iter()
            .filter(|(sheet, _)| !rewalk.contains(sheet))
            .filter_map(|(sheet, extent)| {
                let areas: Vec<Range> = changed
                    .iter()
                    .filter(|(changed_sheet, _)| *changed_sheet == sheet)
                    .map(|(_, area)| *area)
                    .collect();
                if areas.is_empty() {
                    return Some((sheet, extent));
                }
                let kept = match change {
                    CellChange::AddOnly => self.grown(sheet, &areas, extent),
                    CellChange::AddOrRemove => self.kept_inside(sheet, &areas, extent),
                    CellChange::Filled => extent.last.map(|last| Extent {
                        last: Some(areas.iter().fold(last, |end, area| {
                            CellPos::new(end.row.max(area.end.row), end.col.max(area.end.col))
                        })),
                        spills: extent.spills,
                    }),
                };
                kept.map(|kept| (sheet, kept))
            })
            .filter(|(sheet, extent)| {
                let model = self.model.get_model();
                spills_unchanged || !(extent.spills || model.may_have_spilled(sheet.0))
            })
            .collect();
        *self.cache_mut() = kept;
    }

    // Clearing or replacing a dynamic array's anchor removes its spill, which may reach past
    // `area`, and no full evaluation follows when the array keeps a file's cached value (a
    // function IronCalc lacks), so `sheet` must be walked again. Read before the edit.
    fn spill_anchored_in(&self, sheet: SheetId, area: Range) -> Option<SheetId> {
        if !self.cache().get(&sheet).is_some_and(|extent| extent.spills) {
            return None;
        }
        let ws = self.model.get_model().workbook.worksheet(sheet.0).ok()?;
        let mut anchored = false;
        walk_within(&ws.sheet_data, area, false, |_, _, cell| {
            anchored = cell.dynamic_range().is_some_and(|size| size != (1, 1));
            if anchored {
                ControlFlow::Break(())
            } else {
                ControlFlow::Continue(())
            }
        });
        anchored.then_some(sheet)
    }

    // Removing a cell shrinks the end only when it sat on the last row or column, so the
    // end holds when every area lies before both. Undoing a dynamic array's anchor also
    // clears the cells it spilled into, outside its area.
    fn kept_inside(&self, sheet: SheetId, areas: &[Range], extent: Extent) -> Option<Extent> {
        let last = extent.last?;
        let inside = areas
            .iter()
            .all(|area| area.end.row < last.row && area.end.col < last.col);
        if extent.spills || !inside {
            return None;
        }
        self.grown(sheet, areas, extent)
    }

    // `None` when the sheet must be walked again: a sheet that had no cells may still hold
    // empty rows, which the walk counts. A full evaluation may spill a dynamic array written
    // here past this end or shrink one inside it, so after one the caller drops a sheet
    // this marks as holding spills.
    fn grown(&self, sheet: SheetId, areas: &[Range], extent: Extent) -> Option<Extent> {
        let last = extent.last?;
        let model = self.model.get_model();
        let ws = model.workbook.worksheet(sheet.0).ok()?;
        let mut end = last;
        let mut may_spill = false;
        for area in areas {
            for_each_within(&ws.sheet_data, *area, |row, col, cell| {
                let at = position(row, col);
                end = CellPos::new(end.row.max(at.row), end.col.max(at.col));
                may_spill = may_spill || model.may_spill(sheet.0, cell);
            });
        }
        Some(Extent {
            last: Some(end),
            spills: extent.spills || may_spill,
        })
    }

    // Only for access that never changes cell content, such as moving the selection
    // to copy; it keeps the cached ends so the next read does not walk the sheet.
    pub(crate) fn select_without_invalidation<T>(
        &mut self,
        access: impl FnOnce(&mut UserModel<'static>) -> T,
    ) -> T {
        access(&mut self.model)
    }

    #[cfg(test)]
    pub(crate) fn walked_end(&self, sheet: SheetId) -> Option<CellPos> {
        let ws = self.model.get_model().workbook.worksheet(sheet.0).ok()?;
        let dimension = ws.dimension();
        Some(position(dimension.max_row, dimension.max_column))
    }

    #[cfg(test)]
    pub(crate) fn pin_used_end(&self, sheet: SheetId, last: CellPos) {
        let extent = Extent {
            last: Some(last),
            spills: false,
        };
        self.cache().insert(sheet, extent);
    }
}

impl Deref for CachedModel {
    type Target = UserModel<'static>;

    fn deref(&self) -> &UserModel<'static> {
        &self.model
    }
}

impl DerefMut for CachedModel {
    fn deref_mut(&mut self) -> &mut UserModel<'static> {
        self.cache_mut().clear();
        self.line_styles
            .get_mut()
            .unwrap_or_else(PoisonError::into_inner)
            .clear();
        self.hidden_rows
            .get_mut()
            .unwrap_or_else(PoisonError::into_inner)
            .clear();
        &mut self.model
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ironcalc::base::Recalculation;

    fn model() -> CachedModel {
        CachedModel::new(UserModel::new_empty("Book1", "en", "UTC", "en").unwrap())
    }

    #[test]
    fn mutable_access_drops_the_cache_but_invalidation_free_access_keeps_it() {
        let mut model = model();
        model.used_end(SheetId(0));
        assert_eq!(model.cache().len(), 1);
        model.select_without_invalidation(|_| ());
        assert_eq!(model.cache().len(), 1);
        let _ = &mut *model;
        assert!(model.cache().is_empty());
    }

    fn type_at(model: &mut CachedModel, sheet: u32, at: &str, text: &str) {
        let pos = CellPos::parse_a1(at).unwrap();
        model.write_within(SheetId(sheet), Range::single(pos), |model| {
            model
                .set_user_input(sheet, row_i32(pos.row), col_i32(pos.col), text)
                .unwrap();
        });
    }

    fn last_recalculation(model: &CachedModel) -> Recalculation {
        model.get_model().last_recalculation()
    }

    fn two_filled_sheets() -> CachedModel {
        let mut model = model();
        model.new_sheet().unwrap();
        model.set_user_input(0, 1, 1, "1").unwrap();
        model.set_user_input(1, 1, 1, "1").unwrap();
        model.used_end(SheetId(0));
        model.used_end(SheetId(1));
        model
    }

    #[test]
    fn an_edit_keeps_the_ends_of_the_other_sheets() {
        let mut model = two_filled_sheets();
        type_at(&mut model, 0, "A1", "2");
        assert_eq!(model.cache().len(), 2);
    }

    fn spill_on_the_second_sheet() -> CachedModel {
        let mut model = two_filled_sheets();
        type_at(&mut model, 1, "A1", "=SEQUENCE(3)");
        assert_eq!(last_recalculation(&model), Recalculation::Full);
        assert!(model.cache().contains_key(&SheetId(0)));
        assert!(!model.cache().contains_key(&SheetId(1)));
        assert_eq!(model.used_end(SheetId(1)), CellPos::parse_a1("A3").unwrap());
        assert!(model.cache().get(&SheetId(1)).unwrap().spills);
        model
    }

    #[test]
    fn edits_that_do_not_evaluate_keep_the_end_of_a_sheet_with_a_spill() {
        let mut model = spill_on_the_second_sheet();
        assert_eq!(last_recalculation(&model), Recalculation::Full);
        bold(&mut model, 0, "C5");
        model.edit_keeping_cells(|model| model.set_rows_height(1, 2, 2, 40.0).unwrap());
        assert_eq!(model.cache().len(), 2);
        assert_cached_ends_match_a_walk(&model);
    }

    #[test]
    fn a_dynamic_formula_drops_the_end_of_its_sheet_only() {
        let mut model = two_filled_sheets();
        type_at(&mut model, 0, "B6", "=SEQUENCE(2,3)");
        assert!(!model.cache().contains_key(&SheetId(0)));
        assert!(model.cache().contains_key(&SheetId(1)));
        assert_eq!(model.used_end(SheetId(0)), CellPos::parse_a1("D7").unwrap());
        assert_cached_ends_match_a_walk(&model);
    }

    #[test]
    fn a_spill_shrunk_while_evaluating_drops_the_end_of_its_sheet() {
        let mut model = two_filled_sheets();
        type_at(&mut model, 1, "A2", "0");
        type_at(&mut model, 1, "A1", "=SEQUENCE(4)");
        assert!(model.cache().contains_key(&SheetId(0)));
        type_at(&mut model, 0, "B1", "=IF(Sheet2!A1>0,SEQUENCE(3),1)");
        assert_eq!(model.get_formatted_cell_value(0, 1, 2).unwrap(), "#SPILL!");
        assert!(!model.cache().contains_key(&SheetId(0)));
        // B1 spills before the evaluation restarts and blocks it; blocking removes the
        // cells it had spilled into.
        assert_eq!(model.walked_end(SheetId(0)), CellPos::parse_a1("B1"));
        assert_eq!(model.used_end(SheetId(0)), CellPos::parse_a1("B1").unwrap());
    }

    #[test]
    fn a_shrunk_spill_ends_its_sheet_at_its_last_cell() {
        let mut model = two_filled_sheets();
        type_at(&mut model, 0, "A1", "10");
        type_at(&mut model, 0, "B1", "=SEQUENCE(A1)");
        assert_eq!(
            model.used_end(SheetId(0)),
            CellPos::parse_a1("B10").unwrap()
        );
        type_at(&mut model, 0, "A1", "3");
        assert_eq!(model.used_end(SheetId(0)), CellPos::parse_a1("B3").unwrap());
        assert_cached_ends_match_a_walk(&model);
    }

    #[test]
    fn an_incremental_edit_keeps_the_end_of_a_sheet_with_a_spill() {
        let mut model = spill_on_the_second_sheet();
        type_at(&mut model, 0, "A1", "2");
        assert_eq!(last_recalculation(&model), Recalculation::Incremental);
        assert!(model.cache().contains_key(&SheetId(1)));
        assert_eq!(
            Some(model.used_end(SheetId(1))),
            model.walked_end(SheetId(1))
        );
    }

    #[test]
    fn a_sheet_with_a_spill_grows_by_an_incremental_write_and_drops_on_a_full_one() {
        let mut model = spill_on_the_second_sheet();
        type_at(&mut model, 1, "D7", "5");
        assert_eq!(last_recalculation(&model), Recalculation::Incremental);
        let grown = model.cache().get(&SheetId(1)).copied().unwrap();
        assert_eq!(grown.last, CellPos::parse_a1("D7"));
        assert!(grown.spills);
        type_at(&mut model, 0, "B1", "=SEQUENCE(2)");
        assert_eq!(last_recalculation(&model), Recalculation::Full);
        assert!(model.cache().is_empty());
        assert_eq!(
            Some(model.used_end(SheetId(0))),
            model.walked_end(SheetId(0))
        );
        assert_eq!(
            Some(model.used_end(SheetId(1))),
            model.walked_end(SheetId(1))
        );
    }

    fn step(model: &mut CachedModel, step: HistoryStep) {
        let (taken, result) = model.take_step(step);
        model.finish_step(taken);
        result.unwrap();
    }

    fn undo(model: &mut CachedModel) {
        step(model, HistoryStep::Undo);
    }

    fn redo(model: &mut CachedModel) {
        step(model, HistoryStep::Redo);
    }

    fn assert_cached_ends_match_a_walk(model: &CachedModel) {
        let cached: Vec<(SheetId, CellPos)> = model
            .cache()
            .iter()
            .map(|(sheet, extent)| (*sheet, extent.last.unwrap_or_default()))
            .collect();
        for (sheet, last) in cached {
            assert_eq!(Some(last), model.walked_end(sheet), "sheet {}", sheet.0);
        }
    }

    #[test]
    fn an_undo_keeps_the_ends_of_the_sheets_it_does_not_touch() {
        let mut model = two_filled_sheets();
        type_at(&mut model, 0, "C3", "x");
        undo(&mut model);
        assert!(model.cache().contains_key(&SheetId(1)));
        assert!(!model.cache().contains_key(&SheetId(0)));
        model.used_end(SheetId(0));
        redo(&mut model);
        assert!(model.cache().contains_key(&SheetId(1)));
        model.used_end(SheetId(0));
        assert_cached_ends_match_a_walk(&model);
    }

    #[test]
    fn an_undo_inside_the_used_area_keeps_its_end() {
        let mut model = two_filled_sheets();
        type_at(&mut model, 0, "D9", "end");
        type_at(&mut model, 0, "B2", "x");
        undo(&mut model);
        assert!(model.cache().contains_key(&SheetId(0)));
        assert_cached_ends_match_a_walk(&model);
        redo(&mut model);
        assert!(model.cache().contains_key(&SheetId(0)));
        assert_cached_ends_match_a_walk(&model);
    }

    #[test]
    fn an_undo_on_the_last_row_drops_its_end() {
        let mut model = two_filled_sheets();
        type_at(&mut model, 0, "D9", "end");
        undo(&mut model);
        assert!(!model.cache().contains_key(&SheetId(0)));
    }

    #[test]
    fn an_undo_of_inserted_rows_drops_only_that_sheets_end() {
        let mut model = two_filled_sheets();
        model.insert_rows(0, 1, 1).unwrap();
        model.used_end(SheetId(0));
        model.used_end(SheetId(1));
        undo(&mut model);
        assert!(!model.cache().contains_key(&SheetId(0)));
        assert!(model.cache().contains_key(&SheetId(1)));
        assert_cached_ends_match_a_walk(&model);
    }

    #[test]
    fn an_undo_of_a_new_sheet_drops_every_end() {
        let mut model = model();
        model.new_sheet().unwrap();
        model.used_end(SheetId(0));
        model.used_end(SheetId(1));
        undo(&mut model);
        assert!(model.cache().is_empty());
    }

    #[test]
    fn an_incremental_undo_keeps_the_end_of_an_untouched_sheet_with_a_spill() {
        let mut model = spill_on_the_second_sheet();
        type_at(&mut model, 0, "B1", "7");
        undo(&mut model);
        assert_eq!(last_recalculation(&model), Recalculation::Incremental);
        assert!(model.cache().contains_key(&SheetId(1)));
        assert_cached_ends_match_a_walk(&model);
    }

    fn bold(model: &mut CachedModel, sheet: u32, range: &str) {
        let range = Range::parse_a1(range).unwrap();
        let area = Area {
            sheet,
            row: row_i32(range.start.row),
            column: col_i32(range.start.col),
            width: i32::from(range.cols()),
            height: i32::try_from(range.rows()).unwrap(),
        };
        model.write_within(SheetId(sheet), range, |model| {
            model.update_range_style(&area, "font.b", "true").unwrap();
        });
    }

    #[test]
    fn a_style_grows_its_sheets_end_and_keeps_the_others() {
        let mut model = two_filled_sheets();
        bold(&mut model, 0, "C5");
        assert_eq!(
            model.cache().get(&SheetId(0)).map(|extent| extent.last),
            Some(CellPos::parse_a1("C5"))
        );
        assert!(model.cache().contains_key(&SheetId(1)));
        assert_cached_ends_match_a_walk(&model);
    }

    #[test]
    fn styling_a_whole_column_reaches_a_row_with_its_own_height() {
        let mut model = two_filled_sheets();
        model.edit_keeping_cells(|model| model.set_rows_height(0, 7, 7, 40.0).unwrap());
        assert_eq!(model.cache().len(), 2);
        bold(&mut model, 0, "A1:A1048576");
        assert!(model.cache().contains_key(&SheetId(1)));
        model.used_end(SheetId(0));
        assert_cached_ends_match_a_walk(&model);
    }

    #[test]
    fn row_heights_hidden_lines_and_panes_keep_every_end() {
        let mut model = two_filled_sheets();
        model.edit_keeping_cells(|model| {
            model.set_rows_height(0, 3, 3, 40.0).unwrap();
            model.set_columns_width(1, 2, 2, 90.0).unwrap();
            model.set_rows_hidden(0, 2, 2, true).unwrap();
            model.set_frozen_rows_count(1, 1).unwrap();
        });
        assert_eq!(model.cache().len(), 2);
        assert_cached_ends_match_a_walk(&model);
        undo(&mut model);
        undo(&mut model);
        assert_eq!(model.cache().len(), 2);
        assert_cached_ends_match_a_walk(&model);
    }

    #[test]
    fn a_formula_that_may_spill_marks_its_sheet_before_it_spills() {
        let mut model = two_filled_sheets();
        type_at(&mut model, 0, "C1", "=IF(B1>0,SEQUENCE(9),0)");
        let anchor = model
            .get_model()
            .workbook
            .worksheet(0)
            .unwrap()
            .cell(1, 3)
            .and_then(Cell::dynamic_range);
        assert_eq!(anchor, Some((1, 1)));
        model.used_end(SheetId(0));
        assert!(model.cache().get(&SheetId(0)).unwrap().spills);
        type_at(&mut model, 0, "B1", "1");
        assert_eq!(last_recalculation(&model), Recalculation::Full);
        assert!(!model.cache().contains_key(&SheetId(0)));
        assert_eq!(model.used_end(SheetId(0)), CellPos::parse_a1("C9").unwrap());
        assert_cached_ends_match_a_walk(&model);
    }

    #[test]
    fn a_dynamic_formula_that_gives_one_value_keeps_the_end_of_its_sheet() {
        let mut model = two_filled_sheets();
        type_at(&mut model, 1, "B1", "=SUM(ABS(A1:A2))");
        model.used_end(SheetId(1));
        assert!(!model.cache().get(&SheetId(1)).unwrap().spills);
        type_at(&mut model, 0, "B1", "=SEQUENCE(2)");
        assert_eq!(last_recalculation(&model), Recalculation::Full);
        assert!(!model.cache().contains_key(&SheetId(0)));
        assert!(model.cache().contains_key(&SheetId(1)));
        assert_cached_ends_match_a_walk(&model);
    }

    #[test]
    fn a_choice_that_spills_drops_the_end_of_its_sheet() {
        let mut model = two_filled_sheets();
        type_at(
            &mut model,
            1,
            "C1",
            "=SWITCH(Sheet1!A1,2,Sheet1!A1:A5,SUM(ABS(A1:A2)))",
        );
        model.used_end(SheetId(1));
        type_at(&mut model, 0, "A1", "2");
        assert_eq!(model.used_end(SheetId(1)), CellPos::parse_a1("C5").unwrap());
        assert_cached_ends_match_a_walk(&model);
    }

    #[test]
    fn failed_lookup_is_not_cached() {
        let model = model();
        assert_eq!(model.used_end(SheetId(9)), CellPos::default());
        assert!(model.cache().is_empty());
    }
}

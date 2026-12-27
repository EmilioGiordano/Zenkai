use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;

use zenkai_agent::tools::MAX_GENERATE_BYTES;
use zenkai_engine::{CellEntry, Engine, EngineError, Follower, Unfollowed, Workbook};
use zenkai_types::{CellPos, CellRef, ContentSpan, Range, SheetChange, SheetId};

// With more areas written, reading every cell costs less than looking for each in them.
const MAX_AREAS_COMPARED: usize = 16;

#[derive(Clone, Debug, PartialEq)]
pub struct CellChange {
    pub cell: CellRef,
    pub old: String,
    pub new: String,
    // What rejecting the change writes back.
    pub before: CellEntry,
    // What the write left, to tell it from what the user changed since.
    pub after: CellEntry,
}

impl CellChange {
    // This change with what the cell held before `older`, which it wrote over. `None` when
    // something else was written there in between.
    fn since(&self, older: &CellChange) -> Option<CellChange> {
        if !self.before.has_content_of(&older.after) {
            return None;
        }
        let before = older.before.clone();
        let formatted_between = !self.before.has_format_of(&older.after);
        Some(CellChange {
            old: older.old.clone(),
            before: if formatted_between {
                before.with_format_of(&self.before)
            } else {
                before
            },
            ..self.clone()
        })
    }
}

// The changes of a write and where the engine was when it left them, to follow them from there.
// The cells are shared, so what runs off the UI thread takes them without copying them.
#[derive(Clone, Debug, PartialEq)]
pub struct Written {
    // The `sheet_key` of the sheet, whose index changes. A write is in one sheet.
    sheet: Option<u32>,
    moves_seen: u64,
    undo_depth: usize,
    // The changes the engine counted when every cell was last read. `None` when none was yet, or
    // when a cell may hold something else without a write in it.
    seen: Option<u64>,
    cells: Arc<Vec<Arc<CellChange>>>,
}

impl Written {
    pub fn now(workbook: &Workbook, sheet: SheetId, cells: Vec<CellChange>) -> Written {
        Written {
            sheet: workbook.sheet_key(sheet),
            moves_seen: workbook.moves_seen(),
            undo_depth: workbook.undo_depth(),
            seen: None,
            cells: Arc::new(cells.into_iter().map(Arc::new).collect()),
        }
    }

    // Moves the changes to where their cells are now and takes out those that cannot be
    // followed. The number of these whose cell is still in the workbook.
    fn follow_cells(&mut self, workbook: &Workbook) -> usize {
        let mut kept = Vec::new();
        let mut lost = 0;
        match self.follower(workbook) {
            Ok((key, sheet, follower)) => {
                let same_index = self.cells.first().is_none_or(|c| c.cell.sheet == sheet);
                if follower.is_still() && same_index {
                    self.retain(|change| follower.place(key, change.cell.pos).is_ok());
                    self.moves_seen = workbook.moves_seen();
                    return 0;
                }
                for change in self.cells.iter() {
                    match moved_change(change, key, sheet, &follower) {
                        Ok(change) => kept.push(Arc::new(change)),
                        Err(Unfollowed::Lost) => lost += 1,
                        Err(Unfollowed::Gone) => {}
                    }
                }
            }
            Err(Unfollowed::Lost) => lost = self.cells.len(),
            Err(Unfollowed::Gone) => {}
        }
        self.cells = Arc::new(kept);
        self.moves_seen = workbook.moves_seen();
        self.seen = None;
        lost
    }

    // Takes out the changes whose cell holds something else now. Reads only the cells written
    // since the last time where that is enough to tell, as an edit writes few of many.
    fn drop_rewritten(&mut self, workbook: &Workbook) {
        let areas = self.areas_written_since(workbook);
        let is_as_it_was = |change: &CellChange| {
            let (row, col) = (change.cell.pos.row.get(), change.cell.pos.col.get());
            areas.as_ref().is_some_and(|areas| {
                change.after.waits_for_a_write(&change.before)
                    && !areas.iter().any(|area| area.contains(row, u32::from(col)))
            })
        };
        self.retain(|change| is_as_it_was(change) || still_written(workbook, change));
        self.seen = Some(workbook.format_edits().seq);
    }

    // `None` when they are not known, or too many to look in each.
    fn areas_written_since(&self, workbook: &Workbook) -> Option<Vec<ContentSpan>> {
        let mut areas = Vec::new();
        for logged in workbook.changes_since(self.seen?)? {
            match logged.change {
                SheetChange::Content(area) if Some(logged.sheet) == self.sheet => areas.push(area),
                SheetChange::Content(_) => {}
                SheetChange::Lines(_) | SheetChange::Unknown => return None,
            }
        }
        (areas.len() <= MAX_AREAS_COMPARED).then_some(areas)
    }

    // The cells are shared with the review on screen, so the list is copied only to drop some.
    fn retain(&mut self, stays: impl Fn(&CellChange) -> bool) {
        if !self.cells.iter().all(|change| stays(change)) {
            Arc::make_mut(&mut self.cells).retain(|change| stays(change));
        }
    }

    // An array formula comes back whole or not at all, so a write over some cells of one that
    // `older` wrote over takes the changes of all of them, with what they held before `older`.
    fn take_arrays_of(&mut self, older: &Written) {
        if !self.is_placed_as(older) {
            return;
        }
        let mut arrays: HashMap<_, Vec<&Arc<CellChange>>> = HashMap::new();
        for change in older.cells.iter() {
            if let Some(array) = shared_array(change) {
                arrays.entry(array).or_default().push(change);
            }
        }
        if arrays.is_empty() {
            return;
        }
        // The changes of a write are kept in row-major order.
        let own = |older: &CellChange| {
            let place = row_major(older);
            let found = self
                .cells
                .binary_search_by_key(&place, |change| row_major(change));
            found.ok().map(|index| &self.cells[index])
        };
        let taken: HashMap<CellRef, Arc<CellChange>> = arrays
            .into_values()
            .filter(|array| is_whole_array(array))
            .filter(|array| array.iter().any(|change| own(change).is_some()))
            .filter_map(|array| {
                array
                    .into_iter()
                    .map(|change| match own(change) {
                        Some(newer) => newer.since(change).map(Arc::new),
                        None => Some(Arc::clone(change)),
                    })
                    .collect::<Option<Vec<_>>>()
            })
            .flatten()
            .map(|change| (change.cell, change))
            .collect();
        if taken.is_empty() {
            return;
        }
        let cells = Arc::make_mut(&mut self.cells);
        cells.retain(|change| !taken.contains_key(&change.cell));
        cells.extend(taken.into_values());
        cells.sort_by_key(|change| row_major(change));
    }

    // Whether the places of both are those of one moment, so they can be compared.
    fn is_placed_as(&self, other: &Written) -> bool {
        self.sheet == other.sheet && self.moves_seen == other.moves_seen
    }

    fn follower(&self, workbook: &Workbook) -> Result<(u32, SheetId, Follower), Unfollowed> {
        let key = self.sheet.ok_or(Unfollowed::Lost)?;
        let follower = workbook.follower(self.moves_seen).ok_or(Unfollowed::Lost)?;
        follower.follows(key, self.undo_depth)?;
        let (sheet, _) = workbook.sheet_of_key(key).ok_or(Unfollowed::Gone)?;
        Ok((key, sheet, follower))
    }
}

fn moved_change(
    change: &CellChange,
    key: u32,
    sheet: SheetId,
    follower: &Follower,
) -> Result<CellChange, Unfollowed> {
    let from = change.cell.pos;
    let pos = follower.place(key, from)?;
    let before = follower.entry(key, from, &change.before)?;
    let after = follower.written(key, from, &change.after)?;
    let shown = |entry: &CellEntry, text: &str| entry.formula().unwrap_or(text).to_string();
    Ok(CellChange {
        cell: CellRef { sheet, pos },
        old: shown(&before, &change.old),
        new: shown(&after, &change.new),
        before,
        after,
    })
}

#[derive(Clone, Debug, PartialEq)]
pub struct Batch {
    pub agent: String,
    pub sheet_name: String,
    pub description: String,
    written: Written,
}

impl Batch {
    pub fn cells(&self) -> &[Arc<CellChange>] {
        &self.written.cells
    }

    // Anything that no longer holds what the agent wrote (a hand edit, an undo, a reject) is
    // out, wherever its cell is now. The number of changes that could not be followed.
    fn catch_up(&mut self, workbook: &Workbook) -> usize {
        let lost = self.follow(workbook);
        self.written.drop_rewritten(workbook);
        lost
    }

    fn follow(&mut self, workbook: &Workbook) -> usize {
        let lost = self.written.follow_cells(workbook);
        let sheet = self
            .written
            .sheet
            .and_then(|key| workbook.sheet_of_key(key));
        if let Some((_, name)) = sheet {
            self.sheet_name = name.to_string();
        }
        lost
    }

    // The workbook may have changed since the user asked for it.
    pub fn reject(mut self, workbook: &mut Workbook) -> Result<(), EngineError> {
        self.catch_up(workbook);
        reject_unchanged(workbook, self.cells().iter().map(Arc::as_ref))
    }

    fn bytes(&self) -> usize {
        self.cells()
            .iter()
            .map(|change| {
                // The entries repeat the old and new inputs, which count once.
                change.old.len()
                    + change.new.len()
                    + change.before.bytes_besides_input()
                    + change.after.bytes_besides_input()
            })
            .sum()
    }
}

// Holds the old and new inputs of several typical writes while bounding long texts; past it
// the oldest writes are kept automatically. A generated table may use at most half of it.
pub const MAX_REVIEW_BYTES: usize = 64 * 1024 * 1024;
const _: () = assert!(MAX_GENERATE_BYTES * 2 <= MAX_REVIEW_BYTES as u64);

fn row_major(change: &CellChange) -> (SheetId, u32, u16) {
    (
        change.cell.sheet,
        change.cell.pos.row.get(),
        change.cell.pos.col.get(),
    )
}

// What the agents changed and the user has not decided on yet, oldest write first. The bar
// works on the oldest batch; a cell written again moves to the newer batch.
#[derive(Clone, Debug, PartialEq)]
pub struct Review {
    batches: Vec<Batch>,
    cursor: usize,
    budget: usize,
    // Counts what the user or an agent does to it, which a follow-up taken before knows nothing
    // of.
    version: u64,
    is_behind: bool,
}

// The review as a batch of edits found it, for the batch to follow its cells off the UI thread.
pub struct FollowUp {
    version: u64,
    batches: Vec<Batch>,
    lost: usize,
}

impl FollowUp {
    pub fn catch_up(mut self, workbook: &Workbook) -> FollowUp {
        let some_are_new = self
            .batches
            .iter()
            .any(|batch| batch.written.seen.is_none());
        self.lost = self
            .batches
            .iter_mut()
            .map(|batch| batch.follow(workbook))
            .sum();
        // Before the cells that a newer batch wrote again leave the older one.
        if some_are_new {
            give_arrays_to_newest(&mut self.batches);
        }
        for batch in &mut self.batches {
            batch.written.drop_rewritten(workbook);
        }
        if some_are_new {
            keep_newest(&mut self.batches);
        }
        self
    }
}

fn give_arrays_to_newest(batches: &mut [Batch]) {
    for index in 1..batches.len() {
        let (older, newer) = batches.split_at_mut(index);
        for batch in older.iter().rev() {
            newer[0].written.take_arrays_of(&batch.written);
        }
    }
}

// Two writes recorded with their places at different moments may be over the same cell.
fn keep_newest(batches: &mut [Batch]) {
    let Some((newest, older)) = batches.split_last_mut() else {
        return;
    };
    let mut taken: HashSet<CellRef> = HashSet::new();
    let mut newer: &Batch = newest;
    for batch in older.iter_mut().rev() {
        taken.extend(newer.cells().iter().map(|change| change.cell));
        batch.written.retain(|change| !taken.contains(&change.cell));
        newer = batch;
    }
}

pub struct CaughtUp {
    pub marks_changed: bool,
    // The changes that left the review because their cells could not be followed.
    pub lost: usize,
    // Handed over because freeing many changes takes longer than a frame.
    pub replaced: Vec<Batch>,
}

impl Default for Review {
    fn default() -> Review {
        Review::with_budget(MAX_REVIEW_BYTES)
    }
}

impl Review {
    pub fn with_budget(budget: usize) -> Review {
        Review {
            batches: Vec::new(),
            cursor: 0,
            budget,
            version: 0,
            is_behind: false,
        }
    }

    pub fn batch_count(&self) -> usize {
        self.batches.len()
    }

    pub fn is_empty(&self) -> bool {
        self.batches.is_empty()
    }

    pub fn current(&self) -> Option<&Batch> {
        self.batches.first()
    }

    pub fn position(&self) -> Option<usize> {
        let batch = self.current()?;
        Some(self.cursor.min(batch.cells().len().saturating_sub(1)) + 1)
    }

    // The number of the oldest changes that left to make room for these. An older change whose
    // place may be from before a move is left for the follow-up, which knows where its cell is.
    pub fn record(
        &mut self,
        agent: String,
        sheet_name: String,
        description: String,
        mut written: Written,
    ) -> usize {
        if written.cells.is_empty() {
            return 0;
        }
        Arc::make_mut(&mut written.cells).sort_by_key(|change| row_major(change));
        for older in self.batches.iter().rev() {
            written.take_arrays_of(&older.written);
        }
        let again: HashSet<CellRef> = written.cells.iter().map(|change| change.cell).collect();
        self.take_out(|older, change| older.is_placed_as(&written) && again.contains(&change.cell));
        self.batches.push(Batch {
            agent,
            sheet_name,
            description,
            written,
        });
        // More edits may have run since the write.
        self.is_behind = true;
        let mut dropped = 0;
        while self.batches.iter().map(Batch::bytes).sum::<usize>() > self.budget {
            dropped += self.batches.remove(0).cells().len();
            self.cursor = 0;
        }
        dropped
    }

    pub fn find(&self, cell: CellRef) -> Option<(&Batch, &CellChange)> {
        self.batches.iter().find_map(|batch| {
            batch
                .cells()
                .iter()
                .find(|change| change.cell == cell)
                .map(|change| (batch, change.as_ref()))
        })
    }

    pub fn marks(&self, sheet: SheetId) -> HashSet<CellPos> {
        self.batches
            .iter()
            .flat_map(Batch::cells)
            .filter(|change| change.cell.sheet == sheet)
            .map(|change| change.cell.pos)
            .collect()
    }

    // The change of `cell`, with those that can only stay or come back with it: the other cells of
    // the array formula that was there, and a formula with the cells it spills over.
    pub fn change_at(&self, cell: CellRef) -> Option<Batch> {
        let (batch, _) = self.find(cell)?;
        let together = cells_together(batch.cells(), cell);
        let is_chosen = |change: &&Arc<CellChange>| together.contains(&change.cell);
        let cells = batch.cells().iter().filter(is_chosen).cloned().collect();
        Some(Batch {
            agent: batch.agent.clone(),
            sheet_name: batch.sheet_name.clone(),
            description: batch.description.clone(),
            written: Written {
                cells: Arc::new(cells),
                ..batch.written
            },
        })
    }

    pub fn keep(&mut self, cell: CellRef) {
        let Some(kept) = self.change_at(cell) else {
            return;
        };
        let kept: HashSet<CellRef> = kept.cells().iter().map(|change| change.cell).collect();
        self.take_out(|_, change| kept.contains(&change.cell));
    }

    pub fn keep_all(&mut self) {
        if !self.batches.is_empty() {
            self.cursor = 0;
            self.version += 1;
            self.batches.remove(0);
        }
    }

    pub fn cursor_cell(&self) -> Option<CellRef> {
        let batch = self.current()?;
        let cells = batch.cells();
        Some(cells[self.cursor.min(cells.len() - 1)].cell)
    }

    fn take_out(&mut self, leaves: impl Fn(&Written, &CellChange) -> bool) {
        for batch in &mut self.batches {
            let written = &batch.written;
            if written.cells.iter().any(|change| leaves(written, change)) {
                let stays = written.cells.iter().filter(|c| !leaves(written, c));
                batch.written.cells = Arc::new(stays.cloned().collect());
            }
        }
        self.version += 1;
        self.tidy();
    }

    pub fn follow(&mut self, cell: CellRef) {
        if let Some(index) = self
            .current()
            .and_then(|batch| batch.cells().iter().position(|change| change.cell == cell))
        {
            self.cursor = index;
        }
    }

    pub fn step(&mut self, forward: bool) -> Option<CellRef> {
        let count = self.current()?.cells().len();
        let at = self.cursor.min(count - 1);
        self.cursor = if forward {
            (at + 1) % count
        } else {
            (at + count - 1) % count
        };
        self.cursor_cell()
    }

    // For before a reject: a change that it leaves alone, as its cell holds something else, must
    // not stay in the review whatever made the cell so.
    pub fn read_every_cell_next(&mut self) {
        for batch in &mut self.batches {
            batch.written.seen = None;
        }
        self.version += 1;
    }

    // Whether a follow-up is due even with no edit to run.
    pub fn is_behind(&self) -> bool {
        self.is_behind && !self.is_empty()
    }

    pub fn follow_up(&mut self) -> Option<FollowUp> {
        self.is_behind = false;
        (!self.is_empty()).then(|| FollowUp {
            version: self.version,
            batches: self.batches.clone(),
            lost: 0,
        })
    }

    // What changed in the review since the follow-up was taken wins, and needs another one.
    pub fn take_followed(&mut self, followed: FollowUp) -> CaughtUp {
        if followed.version != self.version {
            self.is_behind = true;
            return CaughtUp {
                marks_changed: false,
                lost: 0,
                replaced: followed.batches,
            };
        }
        let replaced = std::mem::replace(&mut self.batches, followed.batches);
        let marks_changed = replaced
            .iter()
            .zip(&self.batches)
            .any(|(old, new)| !Arc::ptr_eq(&old.written.cells, &new.written.cells));
        self.tidy();
        CaughtUp {
            marks_changed,
            lost: followed.lost,
            replaced,
        }
    }

    fn tidy(&mut self) {
        self.batches.retain(|batch| !batch.cells().is_empty());
        let count = self.batches.first().map_or(0, |batch| batch.cells().len());
        self.cursor = self.cursor.min(count.saturating_sub(1));
    }
}

pub struct CellBefore {
    pos: CellPos,
    input: String,
    entry: CellEntry,
}

pub fn cells_in(workbook: &Workbook, sheet: SheetId, block: Range) -> Vec<CellBefore> {
    let entries = workbook.cell_entries(sheet, block.positions());
    block
        .positions()
        .zip(entries)
        .map(|(pos, entry)| CellBefore {
            pos,
            input: workbook.input(sheet, pos),
            entry,
        })
        .collect()
}

pub fn changes_since(
    workbook: &Workbook,
    sheet: SheetId,
    before: Vec<CellBefore>,
) -> Vec<CellChange> {
    let entries = workbook.cell_entries(sheet, before.iter().map(|cell| cell.pos));
    before
        .into_iter()
        .zip(entries)
        .filter_map(|(CellBefore { pos, input, entry }, after)| {
            // A time and its text have the same input.
            (!after.is_unchanged_from(&entry)).then(|| CellChange {
                cell: CellRef { sheet, pos },
                old: input,
                new: workbook.input(sheet, pos),
                before: entry,
                after,
            })
        })
        .collect()
}

pub struct RestoreBlock {
    pub sheet: SheetId,
    pub origin: CellPos,
    pub rows: Vec<Vec<CellEntry>>,
}

impl RestoreBlock {
    fn last_row(&self) -> u32 {
        self.origin.row.get() + self.rows.len() as u32 - 1
    }
}

fn still_written(workbook: &Workbook, change: &CellChange) -> bool {
    let CellRef { sheet, pos } = change.cell;
    workbook.still_holds(sheet, pos, &change.after, &change.before)
}

fn shared_array(change: &CellChange) -> Option<(SheetId, CellPos)> {
    let start = change.before.shared_array(change.cell.pos)?;
    Some((change.cell.sheet, start))
}

// Each pass adds what the groups of the last one touch: one or two do, unless arrays and spills
// overlap in a chain.
fn cells_together(changes: &[Arc<CellChange>], chosen: CellRef) -> HashSet<CellRef> {
    let mut written_formulas: HashMap<CellRef, bool> = HashMap::new();
    let mut is_written = |formula: CellRef| {
        *written_formulas
            .entry(formula)
            .or_insert_with(|| changes.iter().any(|change| change.cell == formula))
    };
    let mut together = HashSet::from([chosen]);
    let mut before = 0;
    while before != together.len() {
        before = together.len();
        for change in changes {
            let cell = change.cell;
            if let Some((sheet, pos)) = shared_array(change) {
                let start = CellRef { sheet, pos };
                if together.contains(&start) || together.contains(&cell) {
                    together.extend([start, cell]);
                }
            }
            if let Some((pos, _)) = change.after.spill() {
                let formula = CellRef { pos, ..cell };
                // The formula of the user may spill where the agent only cleared the cells.
                let is_in = together.contains(&formula) || together.contains(&cell);
                if is_in && is_written(formula) {
                    together.extend([formula, cell]);
                }
            }
        }
    }
    together
}

fn is_whole_array(changes: &[&Arc<CellChange>]) -> bool {
    changes
        .iter()
        .any(|change| change.before.array_cells() == Some(changes.len()))
}

// A cell that no longer holds what the agent wrote (changed since by anything the review
// did not see) is left alone, and one the user formatted since keeps that format. The first
// error is given once every block that can be written back is.
pub fn reject_unchanged<'a>(
    workbook: &mut Workbook,
    changes: impl IntoIterator<Item = &'a CellChange>,
) -> Result<(), EngineError> {
    let still_written: Vec<CellChange> = changes
        .into_iter()
        .filter(|change| still_written(workbook, change))
        .cloned()
        .map(|mut change| {
            let now = workbook.cell_entry(change.cell.sheet, change.cell.pos);
            if !now.has_format_of(&change.after) {
                change.before = change.before.with_format_of(&now);
            }
            change
        })
        .collect();
    let mut outcome = Ok(());
    for block in restore_blocks(&still_written) {
        let restored = workbook.restore_entries(block.sheet, block.origin, &block.rows);
        outcome = outcome.and(restored);
    }
    outcome
}

// The old contents back as few rectangles as possible, so each is one engine paste and one
// undo step. An array formula is a block of its own, written once the cells around it are back.
pub fn restore_blocks(changes: &[CellChange]) -> Vec<RestoreBlock> {
    let mut alone: Vec<&CellChange> = Vec::new();
    let mut arrays: BTreeMap<_, Vec<&CellChange>> = BTreeMap::new();
    for change in changes {
        match shared_array(change) {
            Some((sheet, start)) => arrays
                .entry((sheet, start.row, start.col))
                .or_default()
                .push(change),
            None => alone.push(change),
        }
    }
    let mut blocks = rectangles(alone);
    blocks.extend(arrays.into_values().flat_map(rectangles));
    blocks
}

fn rectangles(mut sorted: Vec<&CellChange>) -> Vec<RestoreBlock> {
    sorted.sort_by_key(|change| row_major(change));
    let mut runs: Vec<RestoreBlock> = Vec::new();
    for change in sorted {
        let pos = change.cell.pos;
        let extends = runs.last_mut().filter(|run| {
            run.sheet == change.cell.sheet
                && run.origin.row == pos.row
                && u32::from(run.origin.col.get()) + run.rows[0].len() as u32
                    == u32::from(pos.col.get())
        });
        match extends {
            Some(run) => run.rows[0].push(change.before.clone()),
            None => runs.push(RestoreBlock {
                sheet: change.cell.sheet,
                origin: pos,
                rows: vec![vec![change.before.clone()]],
            }),
        }
    }
    let mut blocks: Vec<RestoreBlock> = Vec::new();
    for run in runs {
        let below = blocks.iter_mut().rev().find(|block| {
            block.sheet == run.sheet
                && block.origin.col == run.origin.col
                && block.rows[0].len() == run.rows[0].len()
                && block.last_row() + 1 == run.origin.row.get()
        });
        match below {
            Some(block) => block.rows.extend(run.rows),
            None => blocks.push(run),
        }
    }
    blocks
}

#[cfg(test)]
mod property;

#[cfg(test)]
mod timing;

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use zenkai_agent::tools::{WriteCells, WriteRequest, plan_write};
    use zenkai_engine::YearlessDates;
    use zenkai_types::{ColIdx, Language, RowIdx, WorkbookId};

    use super::*;

    const SHEET: SheetId = SheetId(0);

    fn cell(a1: &str) -> CellRef {
        CellRef {
            sheet: SHEET,
            pos: CellPos::parse_a1(a1).unwrap(),
        }
    }

    fn change(a1: &str, old: &str, new: &str) -> CellChange {
        CellChange {
            cell: cell(a1),
            old: old.into(),
            new: new.into(),
            before: old.into(),
            after: new.into(),
        }
    }

    fn record(review: &mut Review, agent: &str, changes: Vec<CellChange>) -> usize {
        let written = Written::now(&Workbook::new_empty().unwrap(), SHEET, changes);
        review.record(agent.into(), "Sales".into(), "Write".into(), written)
    }

    fn review_of(changes: Vec<CellChange>) -> Review {
        let mut review = Review::default();
        record(&mut review, "Claude Code", changes);
        review
    }

    fn catch_up(review: &mut Review, workbook: &Workbook) {
        let followed = review.follow_up().unwrap().catch_up(workbook);
        review.take_followed(followed);
    }

    fn reject_all(review: &Review, workbook: &mut Workbook) -> Result<(), EngineError> {
        review.current().unwrap().clone().reject(workbook)
    }

    fn three() -> Review {
        review_of(vec![
            change("B3", "a", "1"),
            change("A1", "b", "2"),
            change("B1", "c", "3"),
        ])
    }

    #[test]
    fn a_write_is_recorded_in_row_major_order() {
        let mut review = three();
        record(&mut review, "Codex", Vec::new());
        let batch = review.current().unwrap();
        assert_eq!(batch.agent, "Claude Code");
        let order: Vec<_> = batch.cells().iter().map(|c| c.cell).collect();
        assert_eq!(order, vec![cell("A1"), cell("B1"), cell("B3")]);
        assert_eq!(review.position(), Some(1));
    }

    #[test]
    fn keeping_a_cell_clears_its_mark_and_the_last_one_ends_the_review() {
        let mut review = three();
        review.keep(cell("B1"));
        assert!(review.find(cell("B1")).is_none());
        assert!(!review.marks(SHEET).contains(&cell("B1").pos));
        review.keep(cell("A1"));
        review.keep(cell("B3"));
        assert!(review.is_empty());
    }

    #[test]
    fn the_change_of_a_cell_has_its_old_input_and_stays_in_the_review() {
        let review = three();
        let chosen = review.change_at(cell("A1")).unwrap();
        assert_eq!(chosen.cells(), [Arc::new(change("A1", "b", "2"))]);
        assert_eq!(review.current().unwrap().cells().len(), 3);
        assert!(review.change_at(cell("C9")).is_none());
    }

    #[test]
    fn keeping_all_empties_the_review() {
        let mut review = three();
        review.keep_all();
        assert!(review.is_empty());
        assert!(review.marks(SHEET).is_empty());
        review.keep_all();
    }

    // An agent wrote `x` over the `a` of A5, and a batch that inserts a row above it starts.
    fn an_insert_running_above_a_write() -> (Workbook, Review, FollowUp) {
        let mut workbook = Workbook::new_empty().unwrap();
        workbook.set_input(SHEET, cell("A5").pos, "a").unwrap();
        let changes = write_over(&mut workbook, "A5", &[&["x"]]);
        let mut review = Review::default();
        record_now(&mut review, &workbook, changes);
        catch_up(&mut review, &workbook);
        let running = review.follow_up().unwrap();
        let first = cell("A1").pos.row;
        workbook.insert_rows(SHEET, first, 1).unwrap();
        (workbook, review, running)
    }

    fn record_now(review: &mut Review, workbook: &Workbook, changes: Vec<CellChange>) {
        let written = Written::now(workbook, SHEET, changes);
        review.record("Codex".into(), "Sheet1".into(), "Write".into(), written);
    }

    fn marked(review: &Review) -> BTreeSet<String> {
        let marks = review.marks(SHEET).into_iter();
        marks.map(|pos| pos.to_string()).collect()
    }

    fn cells_named(names: &[&str]) -> BTreeSet<String> {
        names.iter().map(|name| (*name).to_string()).collect()
    }

    #[test]
    fn a_write_where_an_older_one_was_before_an_insert_leaves_it_in_the_review() {
        for recorded_before_the_batch_ends in [true, false] {
            let (mut workbook, mut review, running) = an_insert_running_above_a_write();
            let changes = write_over(&mut workbook, "A5", &[&["x"]]);
            let followed = running.catch_up(&workbook);
            if recorded_before_the_batch_ends {
                record_now(&mut review, &workbook, changes);
                review.take_followed(followed);
            } else {
                review.take_followed(followed);
                record_now(&mut review, &workbook, changes);
            }
            assert!(review.is_behind());
            catch_up(&mut review, &workbook);
            assert_eq!(marked(&review), cells_named(&["A5", "A6"]));
            for _ in 0..2 {
                reject_all(&review, &mut workbook).unwrap();
                catch_up(&mut review, &workbook);
            }
            assert_eq!(shown(&workbook, ["A5", "A6", "A7"]), ["", "a", ""]);
            assert!(review.is_empty());
        }
    }

    #[test]
    fn a_write_over_an_older_one_moved_by_the_same_batch_takes_its_place() {
        let (mut workbook, mut review, running) = an_insert_running_above_a_write();
        workbook.set_input(SHEET, cell("A6").pos, "typed").unwrap();
        let changes = write_over(&mut workbook, "A6", &[&["x"]]);
        record_now(&mut review, &workbook, changes);
        review.take_followed(running.catch_up(&workbook));
        catch_up(&mut review, &workbook);
        assert_eq!(review.batch_count(), 1);
        assert_eq!(review.find(cell("A6")).unwrap().1.old, "typed");
    }

    #[test]
    fn a_cell_the_user_wrote_after_an_insert_does_not_take_out_the_one_that_was_there() {
        let (mut workbook, mut review, running) = an_insert_running_above_a_write();
        let at = Range::single(cell("A5").pos);
        workbook.set_input(SHEET, at.start, "x").unwrap();
        workbook.log_overwritten(SHEET, [at]);
        review.take_followed(running.catch_up(&workbook));
        assert_eq!(marked(&review), cells_named(&["A6"]));
        let running = review.follow_up().unwrap();
        let at = Range::single(cell("A6").pos);
        workbook.set_input(SHEET, at.start, "x").unwrap();
        workbook.log_overwritten(SHEET, [at]);
        review.take_followed(running.catch_up(&workbook));
        assert!(review.is_empty(), "the user entered it too");
    }

    #[test]
    fn what_the_user_kept_during_a_follow_up_stays_out_and_asks_for_another() {
        let mut workbook = Workbook::new_empty().unwrap();
        for (a1, text) in [("A1", "2"), ("B1", "3"), ("B3", "1")] {
            workbook.set_input(SHEET, cell(a1).pos, text).unwrap();
        }
        let mut review = three();
        let started = review.follow_up().unwrap();
        assert!(!review.is_behind());
        review.keep(cell("A1"));
        review.take_followed(started.catch_up(&workbook));
        assert!(review.is_behind());
        assert!(review.find(cell("A1")).is_none());
        catch_up(&mut review, &workbook);
        assert!(!review.is_behind());
        assert_eq!(review.current().unwrap().cells().len(), 2);
    }

    #[test]
    fn a_follow_up_with_no_moves_copies_no_change() {
        let mut workbook = Workbook::new_empty().unwrap();
        workbook.set_input(SHEET, cell("A1").pos, "x").unwrap();
        let mut review = review_of(vec![change("A1", "a", "x")]);
        let held = Arc::clone(&review.current().unwrap().cells()[0]);
        catch_up(&mut review, &workbook);
        assert!(Arc::ptr_eq(&held, &review.current().unwrap().cells()[0]));
    }

    #[test]
    fn a_change_leaves_when_a_write_elsewhere_spills_over_its_cell() {
        let mut workbook = Workbook::new_empty().unwrap();
        for (a1, text) in [
            ("D1", "1"),
            ("A1", "=SEQUENCE(D1)"),
            ("A2", "7"),
            ("B1", "8"),
        ] {
            workbook.set_input(SHEET, cell(a1).pos, text).unwrap();
        }
        let mut review = Review::default();
        for a1 in ["A2", "B1"] {
            let over = if a1 == "A2" { "" } else { "x" };
            let changes = write_over(&mut workbook, a1, &[&[over]]);
            record_now(&mut review, &workbook, changes);
        }
        catch_up(&mut review, &workbook);
        assert_eq!(marked(&review), cells_named(&["A2", "B1"]));
        workbook.set_input(SHEET, cell("D1").pos, "3").unwrap();
        catch_up(&mut review, &workbook);
        assert_eq!(marked(&review), cells_named(&["B1"]));
    }

    #[test]
    fn a_change_in_the_areas_written_is_read_again_however_many_they_are() {
        for writes in [1, MAX_AREAS_COMPARED, MAX_AREAS_COMPARED + 1] {
            let mut workbook = Workbook::new_empty().unwrap();
            let changes = write_over(&mut workbook, "A1", &[&["x", "x"]]);
            let mut review = Review::default();
            record_now(&mut review, &workbook, changes);
            catch_up(&mut review, &workbook);
            for _ in 1..writes {
                workbook.set_input(SHEET, cell("C9").pos, "1").unwrap();
            }
            workbook.set_input(SHEET, cell("B1").pos, "typed").unwrap();
            catch_up(&mut review, &workbook);
            assert_eq!(marked(&review), cells_named(&["A1"]), "{writes}");
        }
    }

    #[test]
    fn a_hand_edit_or_an_undo_takes_the_cell_out() {
        let mut review = three();
        let mut workbook = Workbook::new_empty().unwrap();
        for (a1, input) in [("A1", "2"), ("B1", "typed by hand"), ("B3", "a")] {
            workbook.set_input(SHEET, cell(a1).pos, input).unwrap();
        }
        catch_up(&mut review, &workbook);
        let left: Vec<_> = review
            .current()
            .unwrap()
            .cells()
            .iter()
            .map(|c| c.cell)
            .collect();
        assert_eq!(left, vec![cell("A1")]);
    }

    #[test]
    fn next_and_previous_follow_the_order_and_wrap() {
        let mut review = three();
        assert_eq!(review.step(true), Some(cell("B1")));
        assert_eq!(review.position(), Some(2));
        assert_eq!(review.step(true), Some(cell("B3")));
        assert_eq!(review.step(true), Some(cell("A1")));
        assert_eq!(review.step(false), Some(cell("B3")));
        review.follow(cell("B1"));
        assert_eq!(review.position(), Some(2));
    }

    #[test]
    fn a_cell_written_again_moves_to_the_newer_batch() {
        let mut review = three();
        record(
            &mut review,
            "Codex",
            vec![change("A1", "2", "9"), change("C1", "", "x")],
        );
        assert_eq!(review.current().unwrap().cells().len(), 2);
        assert_eq!(review.find(cell("A1")).unwrap().1.new, "9");
        review.keep_all();
        assert_eq!(review.current().unwrap().agent, "Codex");
    }

    #[test]
    fn restore_blocks_join_contiguous_cells_into_rectangles() {
        let changes = [
            change("A1", "1", "x"),
            change("B1", "2", "x"),
            change("A2", "3", "x"),
            change("B2", "4", "x"),
            change("D2", "5", "x"),
        ];
        let blocks = restore_blocks(&changes);
        assert_eq!(blocks.len(), 2);
        assert_eq!(blocks[0].origin, cell("A1").pos);
        let rows = [["1", "2"], ["3", "4"]].map(|row| row.map(CellEntry::from).to_vec());
        assert_eq!(blocks[0].rows, rows);
        assert_eq!(blocks[1].origin, cell("D2").pos);
    }

    #[test]
    fn one_undo_restores_every_cell_of_an_agent_write() {
        let mut workbook = Workbook::new_empty().unwrap();
        let sheet = workbook.sheets().remove(0);
        workbook
            .set_input(sheet.id, cell("A2").pos, "kept by the user")
            .unwrap();
        let rows: Vec<Vec<String>> = (1..=4)
            .map(|row| (1..=3).map(|col| format!("{}", row * 10 + col)).collect())
            .collect();
        let request = WriteRequest::WriteCells(WriteCells {
            workbook: WorkbookId(0),
            sheet: sheet.name.clone(),
            start: "A1".into(),
            rows,
        });
        let plan = plan_write(&request, &workbook.sheets()).unwrap();
        let block = plan.input_block().unwrap();
        let before = cells_in(&workbook, sheet.id, block);
        plan.apply(&mut workbook).unwrap();
        let changes = changes_since(&workbook, sheet.id, before);
        assert_eq!(changes.len(), 12);
        assert_eq!(
            changes.iter().find(|c| c.cell == cell("A2")).unwrap().old,
            "kept by the user"
        );
        workbook.undo().unwrap();
        for change in &changes {
            assert_eq!(workbook.input(sheet.id, change.cell.pos), change.old);
        }
    }

    #[test]
    fn rejecting_all_restores_the_old_inputs_in_one_undo_step() {
        let mut workbook = Workbook::new_empty().unwrap();
        let sheet = workbook.sheets().remove(0);
        let rows = vec![vec!["a".to_string(), "b".to_string()]; 3];
        workbook
            .set_inputs(sheet.id, cell("A1").pos, &rows)
            .unwrap();
        let rows = vec![vec!["x".to_string(), "y".to_string()]; 3];
        let request = WriteRequest::WriteCells(WriteCells {
            workbook: WorkbookId(0),
            sheet: sheet.name.clone(),
            start: "A1".into(),
            rows,
        });
        let plan = plan_write(&request, &workbook.sheets()).unwrap();
        let before = cells_in(&workbook, sheet.id, plan.input_block().unwrap());
        plan.apply(&mut workbook).unwrap();
        let changes = changes_since(&workbook, sheet.id, before);
        let blocks = restore_blocks(&changes);
        assert_eq!(blocks.len(), 1);
        for block in &blocks {
            workbook
                .restore_entries(block.sheet, block.origin, &block.rows)
                .unwrap();
        }
        assert_eq!(workbook.input(sheet.id, cell("B3").pos), "b");
        workbook.undo().unwrap();
        assert_eq!(workbook.input(sheet.id, cell("B3").pos), "y");
    }

    #[test]
    fn rejecting_a_write_gives_back_times_dates_percents_and_currencies() {
        let cells = ["A1", "B1", "C1", "D1", "E1"];
        let typed = ["10:30", "5/3/2026 10:30", "12%", "$7", "10:30"];
        for over in ["10:30", "-10:30", "5/3/2026", "12%", "x", ""] {
            let mut workbook = Workbook::new_empty().unwrap();
            let sheet = workbook.sheets().remove(0);
            let dates = YearlessDates {
                language: Language::Spanish,
                this_year: 2026,
            };
            for (a1, text) in cells.iter().zip(typed) {
                workbook
                    .enter_typed(sheet.id, cell(a1).pos, text, dates)
                    .unwrap();
            }
            let read = |book: &Workbook| cells.map(|a1| book.cell(sheet.id, cell(a1).pos));
            let before = read(&workbook);
            assert_eq!(before[0].number, Some(0.4375));
            let request = WriteRequest::WriteCells(WriteCells {
                workbook: WorkbookId(0),
                sheet: sheet.name.clone(),
                start: "A1".into(),
                rows: vec![vec![over.to_string(); cells.len()]],
            });
            let plan = plan_write(&request, &workbook.sheets()).unwrap();
            let kept = cells_in(&workbook, sheet.id, plan.input_block().unwrap());
            plan.apply(&mut workbook).unwrap();
            let changes = changes_since(&workbook, sheet.id, kept);
            assert!(changes.iter().any(|change| change.cell == cell("A1")));
            reject_unchanged(&mut workbook, &changes).unwrap();
            assert_eq!(read(&workbook), before, "{over}");
            for _reject in restore_blocks(&changes) {
                workbook.undo().unwrap();
            }
            assert_ne!(read(&workbook), before, "{over} written again");
            workbook.undo().unwrap();
            assert_eq!(read(&workbook), before, "{over} undone");
        }
    }

    fn write_over(workbook: &mut Workbook, start: &str, rows: &[&[&str]]) -> Vec<CellChange> {
        let rows: Vec<Vec<String>> = rows
            .iter()
            .map(|row| row.iter().map(|text| (*text).to_string()).collect())
            .collect();
        let request = WriteRequest::WriteCells(WriteCells {
            workbook: WorkbookId(0),
            sheet: workbook.sheets()[0].name.clone(),
            start: start.into(),
            rows,
        });
        let plan = plan_write(&request, &workbook.sheets()).unwrap();
        let kept = cells_in(workbook, SHEET, plan.input_block().unwrap());
        plan.apply(workbook).unwrap();
        changes_since(workbook, SHEET, kept)
    }

    fn shown(workbook: &Workbook, cells: [&str; 3]) -> [String; 3] {
        cells.map(|a1| workbook.cell(SHEET, cell(a1).pos).text)
    }

    #[test]
    fn rejecting_a_write_over_a_spill_leaves_the_formula_spilling() {
        let writes: [(&str, &[&[&str]]); 3] = [
            ("A2", &[&["x"]]),
            ("A1", &[&["x"], &["y"], &["z"]]),
            ("A1", &[&["x"], &["2"], &["3"]]),
        ];
        for (start, rows) in writes {
            let mut workbook = Workbook::new_empty().unwrap();
            let spill = cell("A1").pos;
            workbook.set_input(SHEET, spill, "=SEQUENCE(3)").unwrap();
            let changes = write_over(&mut workbook, start, rows);
            assert_eq!(changes.len(), rows.len());
            reject_unchanged(&mut workbook, &changes).unwrap();
            assert_eq!(shown(&workbook, ["A1", "A2", "A3"]), ["1", "2", "3"]);
            workbook
                .set_input(SHEET, spill, "=SEQUENCE(3,1,5)")
                .unwrap();
            assert_eq!(shown(&workbook, ["A1", "A2", "A3"]), ["5", "6", "7"]);
        }
    }

    // The agent's own formula spilled over the cells: rejecting it first must not forget them.
    #[test]
    fn a_cell_under_a_spill_the_agent_wrote_comes_back_after_its_formula() {
        let mut workbook = Workbook::new_empty().unwrap();
        let rows = ["7", "8", "9"].map(|text| vec![text.to_string()]);
        workbook.set_inputs(SHEET, cell("A1").pos, &rows).unwrap();
        let changes = write_over(&mut workbook, "A1", &[&["=SEQUENCE(3)"], &[""], &[""]]);
        assert_eq!(shown(&workbook, ["A1", "A2", "A3"]), ["1", "2", "3"]);
        for change in changes {
            reject_unchanged(&mut workbook, &[change]).unwrap();
        }
        assert_eq!(shown(&workbook, ["A1", "A2", "A3"]), ["7", "8", "9"]);
    }

    #[test]
    fn a_formula_and_the_cells_it_spills_over_are_kept_or_rejected_together() {
        let written_over = || {
            let mut workbook = Workbook::new_empty().unwrap();
            let rows = ["7", "8", "9", "10"].map(|text| vec![text.to_string()]);
            workbook.set_inputs(SHEET, cell("A1").pos, &rows).unwrap();
            let written: &[&[&str]] = &[&["=SEQUENCE(3)"], &[""], &[""], &["x"]];
            let review = review_of(write_over(&mut workbook, "A1", written));
            (workbook, review)
        };
        for chosen in ["A1", "A2", "A3"] {
            let (mut workbook, mut review) = written_over();
            review.keep(cell(chosen));
            assert_eq!(review.marks(SHEET), HashSet::from([cell("A4").pos]));
            reject_all(&review, &mut workbook).unwrap();
            assert_eq!(shown(&workbook, ["A1", "A2", "A3"]), ["1", "2", "3"]);
            assert_eq!(workbook.input(SHEET, cell("A4").pos), "10");

            let (mut workbook, review) = written_over();
            let changes = review.change_at(cell(chosen)).unwrap();
            changes.reject(&mut workbook).unwrap();
            assert_eq!(shown(&workbook, ["A1", "A2", "A3"]), ["7", "8", "9"]);
            assert_eq!(workbook.input(SHEET, cell("A4").pos), "x");
        }
    }

    #[test]
    fn cells_cleared_for_the_formula_of_the_user_come_back_one_by_one() {
        let mut workbook = Workbook::new_empty().unwrap();
        let rows = ["=SEQUENCE(3)", "8", "9"].map(|text| vec![text.to_string()]);
        workbook.set_inputs(SHEET, cell("A1").pos, &rows).unwrap();
        let review = review_of(write_over(&mut workbook, "A2", &[&[""], &[""]]));
        assert_eq!(shown(&workbook, ["A1", "A2", "A3"]), ["1", "2", "3"]);
        let changes = review.change_at(cell("A2")).unwrap();
        assert_eq!(changes.cells().len(), 1);
        changes.reject(&mut workbook).unwrap();
        assert_eq!(workbook.input(SHEET, cell("A2").pos), "8");
    }

    // The formula of the agent spills over the first cell of an array it also wrote over.
    #[test]
    fn an_array_under_a_spill_comes_back_whole_with_the_formula() {
        let (_, review) = array_written_over();
        let mut changes: Vec<CellChange> = review
            .current()
            .unwrap()
            .cells()
            .iter()
            .map(|change| change.as_ref().clone())
            .collect();
        let mut spilling = Workbook::new_empty().unwrap();
        let written = write_over(&mut spilling, "A1", &[&["=SEQUENCE(2)"]]);
        for (at, after) in [
            ("A1", &written[0].after),
            ("A2", &spilling.cell_entry(SHEET, cell("A2").pos)),
        ] {
            let change = changes.iter_mut().find(|change| change.cell == cell(at));
            change.unwrap().after = after.clone();
        }
        let review = review_of(changes);
        for chosen in ["A1", "A2", "A3"] {
            let together = review.change_at(cell(chosen)).unwrap();
            let cells: Vec<CellRef> = together.cells().iter().map(|c| c.cell).collect();
            assert_eq!(cells, ["A1", "A2", "A3"].map(cell), "{chosen}");
        }
    }

    #[test]
    fn rejecting_leaves_the_cells_where_the_formula_of_the_user_spills_now() {
        let mut workbook = Workbook::new_empty().unwrap();
        let rows = ["7", "8", "9"].map(|text| vec![text.to_string()]);
        workbook.set_inputs(SHEET, cell("A1").pos, &rows).unwrap();
        let changes = write_over(&mut workbook, "A1", &[&["=SEQUENCE(3)"], &[""], &[""]]);
        let typed = "=SEQUENCE(3,1,100)";
        workbook.set_input(SHEET, cell("A1").pos, typed).unwrap();
        reject_unchanged(&mut workbook, &changes).unwrap();
        assert_eq!(shown(&workbook, ["A1", "A2", "A3"]), ["100", "101", "102"]);
    }

    #[test]
    fn a_reject_after_an_insert_keeps_the_rule_of_the_spills() {
        for (typed, left) in [
            (None, ["7", "8", "9"]),
            (Some("=SEQUENCE(3,1,100)"), ["100", "101", "102"]),
        ] {
            let mut workbook = Workbook::new_empty().unwrap();
            let rows = ["7", "8", "9"].map(|text| vec![text.to_string()]);
            workbook.set_inputs(SHEET, cell("A1").pos, &rows).unwrap();
            let changes = write_over(&mut workbook, "A1", &[&["=SEQUENCE(3)"], &[""], &[""]]);
            let review = review_of(changes);
            workbook.insert_rows(SHEET, cell("A1").pos.row, 1).unwrap();
            if let Some(typed) = typed {
                workbook.set_input(SHEET, cell("A2").pos, typed).unwrap();
            }
            reject_all(&review, &mut workbook).unwrap();
            assert_eq!(shown(&workbook, ["A2", "A3", "A4"]), left);
        }
    }

    #[test]
    fn a_cell_where_another_formula_of_the_agent_spills_is_no_change() {
        let mut workbook = Workbook::new_empty().unwrap();
        workbook
            .set_input(SHEET, cell("A1").pos, "=SEQUENCE(3)")
            .unwrap();
        let changes = write_over(&mut workbook, "A1", &[&["=SEQUENCE(3,1,5)"], &[""], &[""]]);
        let changed: Vec<CellRef> = changes.iter().map(|change| change.cell).collect();
        assert_eq!(changed, [cell("A1")]);
        reject_unchanged(&mut workbook, &changes).unwrap();
        assert_eq!(shown(&workbook, ["A1", "A2", "A3"]), ["1", "2", "3"]);
    }

    // An agent wrote over A1:B3, where A2:A3 held `=D2:D3*2` entered with Ctrl+Shift+Enter.
    fn array_written_over() -> (Workbook, Review) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("array.xlsx");
        let mut file = rust_xlsxwriter::Workbook::new();
        let sheet = file.add_worksheet();
        sheet.write_string(0, 0, "title").unwrap();
        sheet.write_array_formula(1, 0, 2, 0, "{=D2:D3*2}").unwrap();
        file.save(&path).unwrap();
        let mut workbook = zenkai_engine::open_xlsx(&path).unwrap().workbook;
        let rows = ["1", "2"].map(|text| vec![text.to_string()]);
        workbook.set_inputs(SHEET, cell("D2").pos, &rows).unwrap();
        assert_eq!(shown(&workbook, ["A1", "A2", "A3"]), ["title", "2", "4"]);
        let changes = write_over(&mut workbook, "A1", &[&["x", "x"][..]; 3]);
        assert_eq!(changes.len(), 6);
        let mut review = Review::default();
        record_now(&mut review, &workbook, changes);
        (workbook, review)
    }

    fn assert_array_is_back(workbook: &mut Workbook) {
        assert_eq!(shown(workbook, ["A2", "A3", "D2"]), ["2", "4", "1"]);
        assert!(workbook.set_input(SHEET, cell("A3").pos, "9").is_err());
    }

    #[test]
    fn rejecting_all_gives_back_an_array_formula_among_other_cells() {
        let (mut workbook, review) = array_written_over();
        reject_all(&review, &mut workbook).unwrap();
        assert_array_is_back(&mut workbook);
        assert_eq!(shown(&workbook, ["A1", "B1", "B3"]), ["title", "", ""]);
    }

    #[test]
    fn rejecting_a_cell_of_an_array_formula_gives_back_all_of_it() {
        for a1 in ["A2", "A3"] {
            let (mut workbook, mut review) = array_written_over();
            let changes = review.change_at(cell(a1)).unwrap();
            assert_eq!(changes.cells().len(), 2);
            changes.reject(&mut workbook).unwrap();
            catch_up(&mut review, &workbook);
            assert_array_is_back(&mut workbook);
            assert_eq!(shown(&workbook, ["A1", "B1", "B2"]), ["x", "x", "x"]);
            assert_eq!(review.marks(SHEET).len(), 4);
        }
    }

    #[test]
    fn an_array_formula_with_a_cell_the_user_changed_is_refused_and_the_rest_comes_back() {
        let (mut workbook, review) = array_written_over();
        workbook
            .set_input(SHEET, cell("A3").pos, "by hand")
            .unwrap();
        assert!(reject_all(&review, &mut workbook).is_err());
        assert_eq!(
            shown(&workbook, ["A1", "A2", "A3"]),
            ["title", "x", "by hand"]
        );
        assert_eq!(shown(&workbook, ["B1", "B2", "B3"]), ["", "", ""]);
    }

    fn reject_every_batch(review: &mut Review, workbook: &mut Workbook) {
        while !review.is_empty() {
            reject_all(review, workbook).unwrap();
            catch_up(review, workbook);
        }
    }

    #[test]
    fn an_array_formula_an_agent_wrote_over_twice_comes_back() {
        let again: [(&str, &[&[&str]]); 4] = [
            ("A2", &[&["y"], &["y"]]),
            ("A2", &[&["y"]]),
            ("A3", &[&["y"]]),
            ("A2", &[&["x"], &["y"]]),
        ];
        for (start, rows) in again {
            for the_user_wrote_between in [false, true] {
                let (mut workbook, mut review) = array_written_over();
                if the_user_wrote_between {
                    let elsewhere = cell("F9").pos;
                    workbook.set_input(SHEET, elsewhere, "1").unwrap();
                    workbook.log_overwritten(SHEET, [Range::single(elsewhere)]);
                }
                let changes = write_over(&mut workbook, start, rows);
                record_now(&mut review, &workbook, changes);
                catch_up(&mut review, &workbook);
                assert_eq!(review.marks(SHEET).len(), 6);
                reject_every_batch(&mut review, &mut workbook);
                assert_array_is_back(&mut workbook);
                assert_eq!(shown(&workbook, ["A1", "B1", "B3"]), ["title", "", ""]);
            }
        }
    }

    #[test]
    fn what_the_user_wrote_between_two_writes_over_an_array_comes_back() {
        for follows_at_once in [true, false] {
            let (mut workbook, mut review) = array_written_over();
            let by_hand = cell("A3").pos;
            workbook.set_input(SHEET, by_hand, "by hand").unwrap();
            workbook.log_overwritten(SHEET, [Range::single(by_hand)]);
            if follows_at_once {
                catch_up(&mut review, &workbook);
            }
            let changes = write_over(&mut workbook, "A2", &[&["y"], &["y"]]);
            record_now(&mut review, &workbook, changes);
            catch_up(&mut review, &workbook);
            reject_every_batch(&mut review, &mut workbook);
            assert_eq!(
                shown(&workbook, ["A1", "A2", "A3"]),
                ["title", "x", "by hand"]
            );
        }
    }

    // Formulas of an add-in that Zenkai does not have, with the values the file stored for them:
    // one that spills over A1:A3, one in C1 and one entered with Ctrl+Shift+Enter in E1:E2. G1
    // adds up the first.
    fn values_of_an_add_in(path: &std::path::Path) -> Workbook {
        use rust_xlsxwriter::Formula;
        let mut file = rust_xlsxwriter::Workbook::new();
        let sheet = file.add_worksheet();
        let spilled = Formula::new("=_xll.BDH(\"x\")").set_result("7");
        sheet
            .write_dynamic_array_formula(0, 0, 2, 0, spilled)
            .unwrap();
        sheet.write_number(1, 0, 8).unwrap();
        sheet.write_number(2, 0, 9).unwrap();
        let single = Formula::new("=_xll.BDP(\"x\")").set_result("5");
        sheet.write_formula(0, 2, single).unwrap();
        let entered = Formula::new("=_xll.BDS(\"x\")").set_result("3");
        sheet.write_array_formula(0, 4, 1, 4, entered).unwrap();
        sheet.write_number(1, 4, 4).unwrap();
        let total = Formula::new("=SUM(A1:A3)").set_result("24");
        sheet.write_formula(0, 6, total).unwrap();
        file.save(path).unwrap();
        let workbook = zenkai_engine::open_xlsx(path).unwrap().workbook;
        assert_eq!(values_shown(&workbook), VALUES_OF_THE_ADD_IN);
        workbook
    }

    const VALUES_OF_THE_ADD_IN: [&str; 7] = ["7", "8", "9", "5", "3", "4", "24"];

    fn values_shown(workbook: &Workbook) -> [String; 7] {
        ["A1", "A2", "A3", "C1", "E1", "E2", "G1"].map(|a1| workbook.cell(SHEET, cell(a1).pos).text)
    }

    #[test]
    fn an_array_with_stored_values_an_agent_wrote_over_twice_comes_back() {
        for (first, again) in [("A1", "A2"), ("E1", "E2")] {
            let dir = tempfile::tempdir().unwrap();
            let mut workbook = values_of_an_add_in(&dir.path().join("stored.xlsx"));
            let whole: &[&[&str]] = if first == "A1" {
                &[&["x"], &["x"], &["x"]]
            } else {
                &[&["x"], &["x"]]
            };
            let mut review = Review::default();
            for (start, rows) in [(first, whole), (again, &[&["y"][..]][..])] {
                let changes = write_over(&mut workbook, start, rows);
                record_now(&mut review, &workbook, changes);
                catch_up(&mut review, &workbook);
            }
            reject_every_batch(&mut review, &mut workbook);
            assert_eq!(values_shown(&workbook), VALUES_OF_THE_ADD_IN, "{first}");
        }
    }

    #[test]
    fn rejecting_a_write_gives_back_the_values_a_file_stored() {
        let writes: [(&str, &[&[&str]]); 4] = [
            ("A1", &[&["x"], &["x"], &["x"]]),
            ("A1", &[&["7"], &["8"], &["9"]]),
            ("C1", &[&["=1+1"]]),
            ("E1", &[&["x"], &[""]]),
        ];
        for (start, rows) in writes {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("stored.xlsx");
            let mut workbook = values_of_an_add_in(&path);
            let formula = workbook.input(SHEET, cell(start).pos);
            let changes = write_over(&mut workbook, start, rows);
            assert_eq!(changes.len(), rows.len(), "{start}");
            let written = values_shown(&workbook);
            reject_unchanged(&mut workbook, &changes).unwrap();
            assert_eq!(values_shown(&workbook), VALUES_OF_THE_ADD_IN, "{start}");
            assert_eq!(workbook.input(SHEET, cell(start).pos), formula);
            workbook.undo().unwrap();
            assert_eq!(values_shown(&workbook), written, "{start}");
            workbook.redo().unwrap();
            assert_eq!(values_shown(&workbook), VALUES_OF_THE_ADD_IN, "{start}");

            let target = zenkai_engine::SaveTarget::Document;
            let snapshot = workbook.save_snapshot(&path, target).unwrap();
            zenkai_engine::save_xlsx(snapshot).unwrap();
            let reopened = zenkai_engine::open_xlsx(&path).unwrap().workbook;
            assert_eq!(values_shown(&reopened), VALUES_OF_THE_ADD_IN, "{start}");
            assert_eq!(reopened.input(SHEET, cell(start).pos), formula);
        }
    }

    #[test]
    fn undoing_a_write_that_spilled_takes_its_cells_out() {
        for held in ["", "7"] {
            let mut workbook = Workbook::new_empty().unwrap();
            let rows = vec![vec![held.to_string()]; 3];
            workbook.set_inputs(SHEET, cell("A1").pos, &rows).unwrap();
            let changes = write_over(&mut workbook, "A1", &[&["=SEQUENCE(3)"], &[""], &[""]]);
            let mut review = review_of(changes);
            catch_up(&mut review, &workbook);
            assert_eq!(review.marks(SHEET).len(), 3);
            workbook.undo().unwrap();
            catch_up(&mut review, &workbook);
            assert!(review.is_empty(), "{held}");
        }
    }

    #[test]
    fn rejecting_a_write_keeps_the_format_the_user_gave_after_it() {
        for (held, over) in [("3", "5"), ("10:30", "11:30"), ("5/3/2026", "x")] {
            for (code, kept) in [("$#,##0.00", true), ("0%", true), ("", false)] {
                let mut workbook = Workbook::new_empty().unwrap();
                let pos = cell("A1").pos;
                let dates = YearlessDates {
                    language: Language::Spanish,
                    this_year: 2026,
                };
                workbook.enter_typed(SHEET, pos, held, dates).unwrap();
                let before = workbook.cell(SHEET, pos);
                let mut review = review_of(write_over(&mut workbook, "A1", &[&[over]]));
                if kept {
                    workbook
                        .set_number_format(SHEET, Range::single(pos), code)
                        .unwrap();
                }
                catch_up(&mut review, &workbook);
                assert_eq!(review.marks(SHEET).len(), 1, "{held} {code}");
                reject_all(&review, &mut workbook).unwrap();
                let restored = workbook.cell(SHEET, pos);
                assert_eq!(restored.number, before.number, "{held} {code}");
                let expected = if kept {
                    code
                } else {
                    before.style.num_fmt.as_str()
                };
                assert_eq!(restored.style.num_fmt, expected, "{held}");
            }
        }
    }

    #[test]
    fn a_cell_written_with_what_it_held_is_no_change() {
        let mut workbook = Workbook::new_empty().unwrap();
        let rows = vec![vec!["a".to_string(), "5".to_string()]];
        workbook.set_inputs(SHEET, cell("A1").pos, &rows).unwrap();
        let block = Range::new(cell("A1").pos, cell("B1").pos);
        let before = cells_in(&workbook, SHEET, block);
        workbook.set_inputs(SHEET, cell("A1").pos, &rows).unwrap();
        assert!(changes_since(&workbook, SHEET, before).is_empty());
    }

    #[test]
    fn a_cell_names_the_batch_that_owns_it() {
        let mut review = three();
        record(&mut review, "Codex", vec![change("A1", "2", "9")]);
        assert_eq!(review.find(cell("A1")).unwrap().0.agent, "Codex");
        assert_eq!(review.find(cell("B1")).unwrap().0.agent, "Claude Code");
    }

    #[test]
    fn reject_leaves_a_cell_that_is_no_longer_what_the_agent_wrote() {
        let mut workbook = Workbook::new_empty().unwrap();
        let sheet = workbook.sheets().remove(0).id;
        let rows = vec![vec!["a".to_string(), "b".to_string()]];
        workbook.set_inputs(sheet, cell("A1").pos, &rows).unwrap();
        let changes = vec![change("A1", "a", "x"), change("B1", "b", "y")];
        let rows = vec![vec!["x".to_string(), "y".to_string()]];
        workbook.set_inputs(sheet, cell("A1").pos, &rows).unwrap();
        workbook
            .set_input(sheet, cell("B1").pos, "by hand")
            .unwrap();
        reject_unchanged(&mut workbook, &changes).unwrap();
        assert_eq!(workbook.input(sheet, cell("A1").pos), "a");
        assert_eq!(workbook.input(sheet, cell("B1").pos), "by hand");
    }

    #[test]
    fn rewriting_a_large_block_moves_it_to_the_newer_batch_in_one_pass() {
        let block = |new: &str| -> Vec<CellChange> {
            (0..200_000u32)
                .map(|n| CellChange {
                    cell: CellRef {
                        sheet: SheetId(0),
                        pos: CellPos::new(
                            RowIdx::new(n / 2).unwrap(),
                            ColIdx::new((n % 2) as u16).unwrap(),
                        ),
                    },
                    old: String::new(),
                    new: new.to_string(),
                    before: CellEntry::default(),
                    after: new.into(),
                })
                .collect()
        };
        let mut review = Review::default();
        record(&mut review, "A", block("1"));
        record(&mut review, "B", block("2"));
        assert_eq!(review.batch_count(), 1);
        assert_eq!(review.current().unwrap().agent, "B");
        assert_eq!(review.current().unwrap().cells().len(), 200_000);
    }

    #[test]
    fn the_oldest_writes_are_kept_when_the_budget_is_exceeded() {
        let mut review = Review::with_budget(8);
        record(&mut review, "A", vec![change("A1", "ab", "cd")]);
        record(&mut review, "B", vec![change("A2", "ef", "gh")]);
        assert_eq!(review.batch_count(), 2);
        record(&mut review, "C", vec![change("A3", "i", "j")]);
        assert_eq!(review.batch_count(), 2);
        assert_eq!(review.current().unwrap().agent, "B");
        let dropped = record(&mut review, "D", vec![change("A4", "klmno", "pqrst")]);
        assert_eq!(dropped, 3);
        assert_eq!(review.batch_count(), 0);
    }
}
